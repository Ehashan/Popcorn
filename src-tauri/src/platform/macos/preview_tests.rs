//! Tests for the seek previews. The worker is tested with a stand-in engine.
//! The ignored tests drive a real libmpv and measure it:
//!
//! ```sh
//! POPCORN_LIBMPV="$PWD/../build/prefix/lib/libmpv.2.dylib" \
//! POPCORN_PREVIEW_MEDIA=/folder \
//!   cargo test preview_engine -- --ignored --nocapture --test-threads=1
//! ```
//!
//! The folder needs `hdr4k.mkv` (4K HEVC 10-bit PQ) and `h264.mkv` (1080p),
//! both at least two minutes long and with a picture that differs between the
//! times 0 and 60 s, and `topred.mkv` (top half red, bottom half blue, 4:3).

use std::ffi::{c_int, c_void};
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::player::Player;

const LONG: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------- pure parts

#[test]
fn fits_the_picture_inside_the_box() {
    assert_eq!(fit_size(3840, 2160), (320, 180));
    assert_eq!(fit_size(1920, 800), (320, 133));
    assert_eq!(fit_size(640, 480), (240, 180));
    assert_eq!(fit_size(1080, 1920), (101, 180));
    assert_eq!(fit_size(10_000, 10), (320, 2));
    assert_eq!(fit_size(0, 0), (320, 180));
}

#[test]
fn keeps_positions_inside_the_file() {
    assert!((inside(50.0, Some(100.0)) - 50.0).abs() < f64::EPSILON);
    assert!((inside(500.0, Some(100.0)) - 99.0).abs() < f64::EPSILON);
    assert!(inside(-3.0, None).abs() < f64::EPSILON);
    assert!(inside(5.0, Some(0.5)).abs() < f64::EPSILON);
}

#[test]
fn the_mailbox_keeps_only_the_newest_request() {
    let mut mailbox = Mailbox::default();
    assert_eq!(mailbox.put(1), None);
    assert_eq!(mailbox.put(2), Some(1));
    assert_eq!(mailbox.stop(), Some(2));
    assert_eq!(mailbox.put(3), Some(3), "nothing is taken once stopped");
    assert_eq!(mailbox.waiting, None);
}

#[test]
fn three_bad_requests_in_a_row_are_too_many() {
    let mut strikes = Strikes::default();
    assert!(!strikes.record(Outcome::Slow));
    assert!(!strikes.record(Outcome::Failed));
    assert!(!strikes.record(Outcome::Quick), "a good one starts over");
    assert!(!strikes.record(Outcome::Failed));
    assert!(!strikes.record(Outcome::Failed));
    assert!(strikes.record(Outcome::Slow));
    assert!(strikes.record(Outcome::Quick), "off stays off");
}

#[derive(Default)]
struct Counts {
    opened: AtomicUsize,
    live: AtomicUsize,
    grabs: AtomicUsize,
}

struct Fake {
    counts: Arc<Counts>,
    takes: Duration,
    fails: bool,
}

impl Grab for Fake {
    fn grab(&mut self, seconds: f64, _: Instant, _: &AtomicBool) -> AppResult<Frame> {
        self.counts.grabs.fetch_add(1, Ordering::SeqCst);
        // Deliberately deaf to `stop`, to show that nobody waits for us.
        thread::sleep(self.takes);
        if self.fails {
            return Err(failed("broken"));
        }
        Ok(Frame {
            width: seconds as u32,
            height: 1,
            rgba: Vec::new(),
        })
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.counts.live.fetch_sub(1, Ordering::SeqCst);
    }
}

fn fake(idle: Duration, takes: Duration, fails: bool) -> (Previews, Arc<Counts>) {
    let counts = Arc::new(Counts::default());
    let shared = Arc::clone(&counts);
    let previews = Previews::with_engine(idle, move || {
        shared.opened.fetch_add(1, Ordering::SeqCst);
        assert_eq!(shared.live.fetch_add(1, Ordering::SeqCst), 0, "two engines");
        Ok(Box::new(Fake {
            counts: Arc::clone(&shared),
            takes,
            fails,
        }) as Box<dyn Grab>)
    });
    (previews, counts)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + LONG;
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn nothing_starts_before_a_request_and_idle_ends_it() {
    let (previews, counts) = fake(Duration::from_millis(80), Duration::ZERO, false);
    assert_eq!(counts.opened.load(Ordering::SeqCst), 0);
    assert!(!previews.is_working());

    assert_eq!(previews.thumbnail(7.0, LONG).unwrap().width, 7);
    assert_eq!(previews.thumbnail(8.0, LONG).unwrap().width, 8);
    assert_eq!(counts.opened.load(Ordering::SeqCst), 1);

    eventually("the idle shutdown", || {
        counts.live.load(Ordering::SeqCst) == 0 && !previews.is_working()
    });
    assert_eq!(previews.thumbnail(9.0, LONG).unwrap().width, 9);
    assert_eq!(counts.opened.load(Ordering::SeqCst), 2);
}

#[test]
fn a_newer_request_replaces_the_waiting_one() {
    let (previews, counts) = fake(LONG, Duration::from_millis(200), false);
    let previews = Arc::new(previews);
    let ask = |seconds: f64| {
        let previews = Arc::clone(&previews);
        thread::spawn(move || previews.thumbnail(seconds, LONG))
    };
    let first = ask(1.0);
    eventually("the first grab", || {
        counts.grabs.load(Ordering::SeqCst) == 1
    });
    let second = ask(2.0);
    eventually("the second to wait", || {
        lock(&previews.shared.mailbox).waiting.is_some()
    });
    let started = Instant::now();
    let third = ask(3.0);
    let replaced = second.join().unwrap().unwrap_err();
    assert!(started.elapsed() < Duration::from_millis(150), "not prompt");
    assert!(replaced.to_string().contains(REPLACED));
    assert_eq!(first.join().unwrap().unwrap().width, 1);
    assert_eq!(third.join().unwrap().unwrap().width, 3);
    assert_eq!(counts.grabs.load(Ordering::SeqCst), 2);
    assert!(!previews.is_off(), "being replaced is not a strike");
}

#[test]
fn stopping_never_waits_for_the_worker() {
    let (previews, counts) = fake(LONG, Duration::from_millis(500), false);
    let previews = Arc::new(previews);
    let asking = {
        let previews = Arc::clone(&previews);
        thread::spawn(move || previews.thumbnail(1.0, LONG))
    };
    eventually("the grab", || counts.grabs.load(Ordering::SeqCst) == 1);
    let started = Instant::now();
    previews.stop();
    previews.stop();
    assert!(started.elapsed() < Duration::from_millis(100));
    assert!(previews.thumbnail(2.0, LONG).is_err());
    let _ = asking.join().unwrap();
    eventually("the engine to go", || {
        counts.live.load(Ordering::SeqCst) == 0
    });
}

#[test]
fn one_stall_is_one_strike_however_many_requests_wait_behind_it() {
    let (previews, counts) = fake(LONG, Duration::from_millis(900), false);
    let short = Duration::from_millis(150);
    for seconds in 1..=4 {
        assert!(previews.thumbnail(f64::from(seconds), short).is_err());
    }
    assert_eq!(
        counts.grabs.load(Ordering::SeqCst),
        1,
        "the rest only waited"
    );
    assert!(!previews.is_off());
}

#[test]
fn grabs_that_keep_timing_out_still_turn_previews_off() {
    let (previews, counts) = fake(LONG, Duration::from_millis(250), false);
    for done in 1..=STRIKES as usize {
        assert!(!previews.is_off());
        assert!(previews.thumbnail(1.0, Duration::from_millis(150)).is_err());
        assert_eq!(counts.grabs.load(Ordering::SeqCst), done);
        // Let the late grab finish, so the next one starts at once.
        thread::sleep(Duration::from_millis(200));
    }
    assert!(previews.is_off());
    assert!(previews.thumbnail(f64::NAN, LONG).is_err());
}

#[test]
fn failures_turn_previews_off_and_a_failed_core_is_replaced() {
    let (previews, counts) = fake(LONG, Duration::ZERO, true);
    for _ in 0..STRIKES {
        assert!(!previews.is_off());
        assert!(previews.thumbnail(1.0, LONG).is_err());
    }
    assert!(previews.is_off());
    assert_eq!(counts.opened.load(Ordering::SeqCst), STRIKES as usize);
    assert!(previews.thumbnail(1.0, LONG).is_err());
    assert_eq!(counts.grabs.load(Ordering::SeqCst), STRIKES as usize);
}

// --------------------------------------------------------- the real engine

fn media(name: &str) -> Option<String> {
    let folder = std::env::var_os("POPCORN_PREVIEW_MEDIA")?;
    let path = PathBuf::from(folder).join(name);
    assert!(path.is_file(), "missing {}", path.display());
    path.to_str().map(str::to_owned)
}

macro_rules! need_media {
    ($name:expr) => {
        match media($name) {
            Some(path) => path,
            None => {
                println!("skipped: POPCORN_PREVIEW_MEDIA is not set");
                return;
            }
        }
    };
}

const SOFTWARE: &[(&str, &str)] = &[("hwdec", "no")];

extern "C" {
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
}

/// What Activity Monitor calls "Memory", in MB.
fn footprint() -> f64 {
    const RUSAGE_INFO_V2: c_int = 2;
    let mut info = [0_u64; 64];
    // SAFETY: the buffer is larger than `rusage_info_v2`.
    let code = unsafe {
        proc_pid_rusage(
            std::process::id() as c_int,
            RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    };
    assert_eq!(code, 0);
    // A 16 byte uuid, then `ri_phys_footprint` is the eighth counter.
    info[9] as f64 / 1_000_000.0
}

fn engine_threads_gone(previews: &Previews) {
    eventually("the preview worker to end", || !previews.is_working());
}

/// Deterministic "random" positions.
fn positions(count: usize, duration: f64) -> Vec<f64> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 100_000) as f64 / 100_000.0 * duration
        })
        .collect()
}

fn summary(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    let at = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize];
    format!(
        "median {:.0} ms, p95 {:.0} ms, max {:.0} ms (n={})",
        at(0.5),
        at(0.95),
        at(1.0),
        times.len()
    )
}

/// The mean difference per colour channel.
fn difference(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let total: u64 = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    total as f64 / (a.rgba.len() as f64 * 0.75)
}

fn save_ppm(frame: &Frame, name: &str) {
    let Some(folder) = std::env::var_os("POPCORN_PREVIEW_MEDIA") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    for pixel in frame.rgba.as_chunks::<4>().0.iter() {
        bytes.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(PathBuf::from(folder).join(name), bytes).unwrap();
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

fn grab(previews: &Previews, seconds: f64) -> Frame {
    previews.thumbnail(seconds, LONG).unwrap()
}

#[test]
#[ignore = "needs libmpv and POPCORN_PREVIEW_MEDIA"]
fn preview_engine_pictures_are_upright_and_fresh() {
    let upright = Previews::new(need_media!("topred.mkv"));
    let frame = grab(&upright, 5.0);
    save_ppm(&frame, "out-topred.ppm");
    assert_eq!((frame.width, frame.height), (240, 180));
    assert_eq!(frame.rgba.len(), 240 * 180 * 4);
    let (top, bottom) = (pixel(&frame, 120, 20), pixel(&frame, 120, 160));
    println!("top {top:?}, bottom {bottom:?}");
    assert!(top[0] > 200 && top[2] < 60, "the top row is not red");
    assert!(bottom[2] > 200 && bottom[0] < 60, "the bottom is not blue");
    assert!(frame.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));

    for name in ["hdr4k.mkv", "h264.mkv"] {
        let path = need_media!(name);
        // Cold cores have no earlier frame, so these cannot be stale.
        let times = [3.0, 17.0, 29.0, 41.0, 55.0];
        let wanted: Vec<Frame> = times
            .iter()
            .map(|&t| grab(&Previews::new(path.clone()), t))
            .collect();
        // The test picture changes little from one time to another.
        for pair in wanted.windows(2) {
            assert!(difference(&pair[0], &pair[1]) > 0.3, "times look alike");
        }
        save_ppm(&wanted[1], &format!("out-{name}.ppm"));

        let warm = Previews::new(path);
        let mut worst = 0.0_f64;
        for round in 0..60 {
            let index = (round * 3 + round / 5) % times.len();
            let frame = grab(&warm, times[index]);
            let off = difference(&frame, &wanted[index]);
            worst = worst.max(off);
            let nearest = (0..times.len())
                .min_by(|&a, &b| {
                    difference(&frame, &wanted[a]).total_cmp(&difference(&frame, &wanted[b]))
                })
                .unwrap();
            assert_eq!(nearest, index, "round {round}: a stale picture");
        }
        println!("{name}: 60 warm frames all fresh, worst difference {worst:.2}");
        assert!(worst < 0.1);

        // The ends of the file and nonsense must still give a picture.
        for seconds in [0.0, 1e9, -5.0, 0.0] {
            grab(&warm, seconds);
        }

        let mean: f64 = wanted[1]
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0)
            .sum::<f64>()
            / f64::from(wanted[1].width * wanted[1].height);
        println!(
            "{name}: {}x{} mean level {mean:.1}",
            wanted[1].width, wanted[1].height
        );
        assert!((40.0..215.0).contains(&mean), "black or blown out");
    }
}

fn latency(path: &str, label: &str, extra: &'static [(&'static str, &'static str)]) {
    // The clips are ten and five minutes long.
    let duration = if path.ends_with("h264.mkv") {
        290.0
    } else {
        590.0
    };
    let mut cold = Vec::new();
    for seconds in positions(12, duration) {
        let previews = Previews::with_options(path.to_owned(), extra);
        let started = Instant::now();
        grab(&previews, seconds);
        cold.push(started.elapsed().as_secs_f64() * 1000.0);
        previews.stop();
        engine_threads_gone(&previews);
    }
    let previews = Previews::with_options(path.to_owned(), extra);
    grab(&previews, 1.0);
    let warm = positions(120, duration)
        .into_iter()
        .map(|seconds| {
            let started = Instant::now();
            grab(&previews, seconds);
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    println!("{label} cold: {}", summary(cold));
    println!("{label} warm: {}", summary(warm));
}

#[test]
#[ignore = "needs libmpv and POPCORN_PREVIEW_MEDIA"]
fn preview_engine_latency() {
    for name in ["hdr4k.mkv", "h264.mkv"] {
        let path = need_media!(name);
        let stop = AtomicBool::new(false);
        let core = Core::open(&path, &[], 5.0, Instant::now() + LONG, &stop).unwrap();
        println!(
            "{name}: hwdec-current {:?}",
            core.mpv.get_string("hwdec-current")
        );
        drop(core);
        latency(&path, &format!("{name} hardware"), &[]);
        latency(&path, &format!("{name} software"), SOFTWARE);
    }
}

/// Plays the way the app does, drawing every frame at 1080p, until `stop`.
struct MainPlayer {
    mpv: Arc<Mpv>,
    renderer: Arc<Renderer>,
    thread: Option<thread::JoinHandle<()>>,
}

impl MainPlayer {
    fn start(path: &str) -> Self {
        let mpv = Mpv::new(&[("ao", "null")]).unwrap();
        let renderer = Renderer::new(Arc::clone(&mpv)).unwrap();
        let drawing = Arc::clone(&renderer);
        let thread = thread::spawn(move || {
            let target = Offscreen::new(&drawing, 1920, 1080).unwrap();
            while drawing.signal().wait() {
                target.present();
            }
        });
        mpv.load(path, Some(100.0)).unwrap();
        Self {
            mpv,
            renderer,
            thread: Some(thread),
        }
    }

    fn drops(&self) -> (f64, f64) {
        let read = |name| self.mpv.get_f64(name).unwrap_or(0.0);
        (read("frame-drop-count"), read("decoder-frame-drop-count"))
    }
}

impl Drop for MainPlayer {
    fn drop(&mut self) {
        self.renderer.signal().stop();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
        self.renderer.shutdown();
    }
}

#[test]
#[ignore = "needs libmpv and POPCORN_PREVIEW_MEDIA"]
fn preview_engine_memory_and_playback() {
    let path = need_media!("hdr4k.mkv");
    println!("empty process: {:.0} MB", footprint());
    let main = MainPlayer::start(&path);
    thread::sleep(Duration::from_secs(6));

    let measure_playback = |label: &str, previews: Option<&Previews>| {
        let before = main.drops();
        let from = main.mpv.get_f64("time-pos").unwrap();
        let started = Instant::now();
        let mut asked = 0;
        let mut peak = footprint();
        for seconds in positions(10_000, 590.0) {
            if started.elapsed() > Duration::from_secs(10) {
                break;
            }
            if let Some(previews) = previews {
                grab(previews, seconds);
                asked += 1;
                // About as fast as the UI asks while the mouse moves.
                thread::sleep(Duration::from_millis(60));
            } else {
                thread::sleep(Duration::from_millis(100));
            }
            peak = peak.max(footprint());
        }
        let after = main.drops();
        let moved = main.mpv.get_f64("time-pos").unwrap() - from;
        println!(
            "{label}: played {moved:.1}s in {:.1}s, dropped {} + {} decoder, {asked} previews, peak {peak:.0} MB",
            started.elapsed().as_secs_f64(),
            after.0 - before.0,
            after.1 - before.1,
        );
        peak
    };

    measure_playback("4K playing alone", None);
    // The player's own buffers must be full before there is a baseline.
    let before_second = footprint();
    measure_playback("4K playing alone again", None);
    let playing = footprint();
    println!(
        "drift while playing alone: {:+.0} MB",
        playing - before_second
    );
    let previews = Previews::new(path.clone());
    let peak = measure_playback("4K playing with previews", Some(&previews));
    println!(
        "added while previewing (hardware): {:.0} MB",
        peak - playing
    );
    previews.stop();
    engine_threads_gone(&previews);
    thread::sleep(Duration::from_secs(3));
    println!(
        "after stop: {:+.0} MB from before previews",
        footprint() - playing
    );
    measure_playback("4K playing alone after previews", None);
    println!(
        "10 s later: {:+.0} MB from before previews",
        footprint() - playing
    );

    // The idle timeout gives the memory back the same way.
    let idle = Previews::with_engine(Duration::from_secs(1), {
        let path = path.clone();
        move || {
            Ok(Box::new(Engine {
                path: path.clone(),
                extra: &[],
                core: None,
            }) as Box<dyn Grab>)
        }
    });
    let base = footprint();
    grab(&idle, 30.0);
    grab(&idle, 90.0);
    let active = footprint();
    engine_threads_gone(&idle);
    thread::sleep(Duration::from_secs(3));
    println!(
        "second use: {:+.0} MB active, {:+.0} MB after the idle shutdown",
        active - base,
        footprint() - base
    );

    let software = Previews::with_options(path, SOFTWARE);
    let base = footprint();
    let peak = measure_playback("4K playing with software previews", Some(&software));
    println!("added while previewing (software): {:.0} MB", peak - base);
}

#[test]
#[ignore = "needs libmpv and POPCORN_PREVIEW_MEDIA"]
fn preview_engine_survives_create_and_destroy() {
    let path = need_media!("hdr4k.mkv");
    let mut after = Vec::new();
    for round in 0..20 {
        let previews = Previews::new(path.clone());
        grab(&previews, 7.0 + f64::from(round));
        grab(&previews, 200.0);
        previews.stop();
        engine_threads_gone(&previews);
        thread::sleep(Duration::from_millis(250));
        after.push(footprint());
    }
    println!(
        "after each of 20 rounds, MB: {:?}",
        after.iter().map(|m| m.round()).collect::<Vec<_>>()
    );
    assert!(after[19] - after[4] < 10.0, "memory keeps growing");

    // Stopped at every stage of loading: nothing hangs and nothing waits.
    let mut slowest = Duration::ZERO;
    for round in 0..40_u64 {
        let previews = Arc::new(Previews::new(path.clone()));
        let asking = {
            let previews = Arc::clone(&previews);
            thread::spawn(move || previews.thumbnail(100.0, LONG).map(|_| ()))
        };
        thread::sleep(Duration::from_millis(round * 7));
        let started = Instant::now();
        previews.stop();
        slowest = slowest.max(started.elapsed());
        let _ = asking.join().unwrap();
        engine_threads_gone(&previews);
    }
    println!("slowest stop(): {slowest:?}");
    assert!(slowest < Duration::from_millis(100));

    // A broken file fails cleanly and turns itself off.
    let broken = std::env::temp_dir().join("popcorn-broken-preview.mkv");
    std::fs::write(&broken, b"not a video at all").unwrap();
    let previews = Previews::new(broken.to_str().unwrap().to_owned());
    for _ in 0..STRIKES {
        let error = previews.thumbnail(1.0, LONG).unwrap_err();
        println!("broken file: {error}");
    }
    assert!(previews.is_off());
    engine_threads_gone(&previews);
    std::fs::remove_file(broken).unwrap();

    thread::sleep(Duration::from_secs(1));
    let report = std::process::Command::new("leaks")
        .arg(std::process::id().to_string())
        .output();
    match report {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines().filter(|l| l.contains("leaks for")) {
                println!("{line}");
            }
            let ours = text.lines().filter(|l| l.contains("popcorn")).count();
            println!("leak report lines naming popcorn: {ours}");
        }
        Err(error) => println!("leaks could not run: {error}"),
    }
}
