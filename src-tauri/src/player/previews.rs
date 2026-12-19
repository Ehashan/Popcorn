//! Small frames for the seek bar, from a second, quiet mpv core.
//!
//! Nothing exists until a frame is first asked for. One worker thread then owns
//! the core, its render context and its framebuffer, and gives them all up
//! after `IDLE` without a request.
//!
//! Threading rules, as in `session.rs`: nothing ever joins the worker, so
//! `stop` is safe on any thread, including the main one. The mailbox and the
//! strike count are only locked for a moment, never while mpv or OpenGL is in
//! use, and never both at once.
//!
//! "Three slow or failed requests in a row turn previews off for this file" is
//! decided here, in `Previews::thumbnail`, which is the only place that knows
//! how long the caller really waited. A request that was only waiting behind
//! another one says nothing about the file: it ends as "busy" (`is_busy`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::gl::{Offscreen, Renderer};
use super::mpv::{Event, EventReader, Mpv};
use crate::error::{AppError, AppResult};
use crate::state::lock;

/// The largest preview. The video is fitted inside it.
const MAX_WIDTH: u32 = 320;
const MAX_HEIGHT: u32 = 180;
/// With no request for this long, the whole engine goes.
const IDLE: Duration = Duration::from_secs(15);
/// The longest the engine tries for one frame before giving up on its core.
const GRAB_LIMIT: Duration = Duration::from_secs(4);
/// A frame that took longer than this counts against the file.
const SLOW: Duration = Duration::from_secs(1);
/// This many bad requests in a row turn previews off for the file.
const STRIKES: u32 = 3;
/// How long the worker waits for a frame before it looks at mpv's events.
const POLL: Duration = Duration::from_millis(2);

/// One picture: opaque RGBA, `width * height * 4` bytes, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn failed(why: &str) -> AppError {
    AppError::Player(why.to_owned())
}

fn turned_off() -> AppError {
    failed("previews are off for this file")
}

/// Holds at most one waiting request: only the newest position matters.
struct Mailbox<T> {
    waiting: Option<T>,
    stopped: bool,
    /// A worker thread exists and will look here again.
    working: bool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self {
            waiting: None,
            stopped: false,
            working: false,
        }
    }
}

impl<T> Mailbox<T> {
    /// Leaves a request. Returns the one nobody will answer now: the one it
    /// replaced, or the request itself once stopped.
    fn put(&mut self, request: T) -> Option<T> {
        if self.stopped {
            Some(request)
        } else {
            self.waiting.replace(request)
        }
    }

    /// No more requests are taken. Returns the one left waiting.
    fn stop(&mut self) -> Option<T> {
        self.stopped = true;
        self.waiting.take()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Quick,
    Slow,
    Failed,
}

/// Counts bad requests in a row.
#[derive(Default)]
struct Strikes(u32);

impl Strikes {
    /// True once there have been too many.
    fn record(&mut self, outcome: Outcome) -> bool {
        match outcome {
            // Once off, always off: a late success does not undo it.
            Outcome::Quick if self.0 < STRIKES => self.0 = 0,
            Outcome::Quick => {}
            Outcome::Slow | Outcome::Failed => self.0 = self.0.saturating_add(1),
        }
        self.0 >= STRIKES
    }
}

/// The largest size with the video's shape that fits the preview box.
fn fit_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (MAX_WIDTH, MAX_HEIGHT);
    }
    let scale =
        (f64::from(MAX_WIDTH) / f64::from(width)).min(f64::from(MAX_HEIGHT) / f64::from(height));
    let side = |value: u32, max: u32| {
        // In range after the clamp, so the cast cannot lose anything.
        (f64::from(value) * scale)
            .round()
            .clamp(2.0, f64::from(max)) as u32
    };
    (side(width, MAX_WIDTH), side(height, MAX_HEIGHT))
}

/// What makes the frames. The real one is `Engine`; tests use a stand-in.
trait Grab {
    /// The frame at or just before `seconds`. Gives up soon after `stop` is
    /// set or `deadline` passes.
    fn grab(&mut self, seconds: f64, deadline: Instant, stop: &AtomicBool) -> AppResult<Frame>;
}

/// Makes an engine. Called on the worker thread, with the first position.
type Open = dyn Fn() -> AppResult<Box<dyn Grab>> + Send + Sync;

type Reply = SyncSender<AppResult<Frame>>;

struct Request {
    seconds: f64,
    /// After this the caller has given up, so there is no point starting.
    expires: Instant,
    reply: Reply,
    /// When the worker began on it; unset while it only waits its turn.
    started: Arc<OnceLock<Instant>>,
}

impl Request {
    fn answer(self, result: AppResult<Frame>) {
        // The caller may be gone, which is fine.
        let _ = self.reply.try_send(result);
    }
}

struct Shared {
    mailbox: Mutex<Mailbox<Request>>,
    wake: Condvar,
    /// Also read inside a grab, without the mailbox lock.
    stopped: AtomicBool,
    strikes: Mutex<Strikes>,
    off: AtomicBool,
    idle: Duration,
    open: Box<Open>,
}

impl Shared {
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let waiting = lock(&self.mailbox).stop();
        if let Some(request) = waiting {
            request.answer(Err(turned_off()));
        }
        self.wake.notify_all();
    }

    fn record(&self, outcome: Outcome) {
        let too_many = lock(&self.strikes).record(outcome);
        if too_many && !self.off.swap(true, Ordering::SeqCst) {
            log::warn!("seek previews are too slow for this file; turning them off");
            self.stop();
        }
    }

    /// Waits for the next request, for at most `idle`. `None` means there was
    /// none in time, or that we were stopped.
    fn next_request(&self) -> Option<Request> {
        let mailbox = lock(&self.mailbox);
        let (mut mailbox, _) = self
            .wake
            .wait_timeout_while(mailbox, self.idle, |m| m.waiting.is_none() && !m.stopped)
            .unwrap_or_else(PoisonError::into_inner);
        mailbox.waiting.take()
    }

    /// True if the worker may end. Otherwise a request arrived in the meantime
    /// and the same worker takes it, so two engines never exist at once.
    fn retire(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let done = mailbox.stopped || mailbox.waiting.is_none();
        if done {
            mailbox.working = false;
        }
        done
    }

    fn work(&self) {
        let mut engine: Option<Box<dyn Grab>> = None;
        loop {
            let Some(request) = self.next_request() else {
                // Idle or stopped: the memory goes back before anything else.
                engine = None;
                if self.retire() {
                    return;
                }
                continue;
            };
            if Instant::now() >= request.expires {
                request.answer(Err(failed(BUSY)));
                continue;
            }
            // Only this thread sets it, and only here.
            let _ = request.started.set(Instant::now());
            let result = self.serve(&mut engine, request.seconds);
            if let Err(error) = &result {
                log::debug!("no preview: {error}");
                // A core that failed once is not trusted again.
                engine = None;
            }
            request.answer(result);
        }
    }

    fn serve(&self, engine: &mut Option<Box<dyn Grab>>, seconds: f64) -> AppResult<Frame> {
        let deadline = Instant::now() + GRAB_LIMIT;
        let engine = match engine {
            Some(engine) => engine,
            None => engine.insert((self.open)()?),
        };
        engine.grab(seconds, deadline, &self.stopped)
    }
}

/// The seek previews of one file. Cheap until the first `thumbnail`.
pub struct Previews {
    shared: Arc<Shared>,
}

impl Previews {
    pub fn new(path: String) -> Self {
        Self::with_options(path, &[])
    }

    fn with_options(path: String, extra: &'static [(&'static str, &'static str)]) -> Self {
        Self::with_engine(IDLE, move || {
            Ok(Box::new(Engine {
                path: path.clone(),
                extra,
                core: None,
            }) as Box<dyn Grab>)
        })
    }

    fn with_engine(
        idle: Duration,
        open: impl Fn() -> AppResult<Box<dyn Grab>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                mailbox: Mutex::default(),
                wake: Condvar::new(),
                stopped: AtomicBool::new(false),
                strikes: Mutex::default(),
                off: AtomicBool::new(false),
                idle,
                open: Box::new(open),
            }),
        }
    }

    /// True once too many requests in a row were slow or failed.
    pub fn is_off(&self) -> bool {
        self.shared.off.load(Ordering::SeqCst)
    }

    /// The picture at about `seconds` (the keyframe at or before it).
    ///
    /// Blocks for up to `timeout`, so call it from a blocking task, never on
    /// the main thread. A newer call replaces one that is still waiting its
    /// turn, and the replaced call returns an error at once.
    pub fn thumbnail(&self, seconds: f64, timeout: Duration) -> AppResult<Frame> {
        if !seconds.is_finite() {
            return Err(failed("that is not a time"));
        }
        if self.is_off() {
            return Err(turned_off());
        }
        let asked = Instant::now();
        let (reply, answer) = mpsc::sync_channel(1);
        let started = Arc::new(OnceLock::new());
        self.post(Request {
            seconds: seconds.max(0.0),
            expires: asked + timeout,
            reply,
            started: Arc::clone(&started),
        })?;
        match answer.recv_timeout(timeout) {
            Ok(Ok(frame)) => {
                let slow = asked.elapsed() > SLOW;
                self.shared
                    .record(if slow { Outcome::Slow } else { Outcome::Quick });
                Ok(frame)
            }
            Ok(Err(error)) => {
                // Being passed over or stopped says nothing about the file.
                if !is_busy(&error) && !self.shared.stopped.load(Ordering::SeqCst) {
                    self.shared.record(Outcome::Failed);
                }
                Err(error)
            }
            Err(RecvTimeoutError::Timeout) => {
                // Only a frame that was really being worked on for a while
                // counts: one stall must not count again for every request
                // that waits behind it, or that is begun just before the end.
                let enough = SLOW.min(timeout / 2);
                if started.get().is_some_and(|at| at.elapsed() >= enough) {
                    self.shared.record(Outcome::Slow);
                    Err(failed("the preview took too long"))
                } else {
                    Err(failed(BUSY))
                }
            }
            Err(RecvTimeoutError::Disconnected) => Err(failed("the preview was dropped")),
        }
    }

    fn post(&self, request: Request) -> AppResult<()> {
        let mut mailbox = lock(&self.shared.mailbox);
        if mailbox.stopped {
            return Err(turned_off());
        }
        if let Some(replaced) = mailbox.put(request) {
            replaced.answer(Err(failed(REPLACED)));
        }
        if !mailbox.working {
            let shared = Arc::clone(&self.shared);
            thread::Builder::new()
                .name("previews".into())
                .spawn(move || shared.work())?;
            mailbox.working = true;
        }
        drop(mailbox);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Ends the previews of this file. Never waits for the worker, which
    /// frees its core by itself. Safe on any thread, and safe to repeat.
    pub fn stop(&self) {
        self.shared.stop();
    }

    #[cfg(test)]
    fn is_working(&self) -> bool {
        lock(&self.shared.mailbox).working
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.stop();
    }
}

const REPLACED: &str = "a newer preview was asked for";
const BUSY: &str = "the preview engine is busy";

/// True if a request ended without the file having had its chance: it was
/// replaced, or still waiting its turn. Neither side counts it as a failure.
pub fn is_busy(error: &AppError) -> bool {
    matches!(error, AppError::Player(why) if why == REPLACED || why == BUSY)
}

/// An open core. The fields drop in this order: the framebuffer, the event
/// reader, then the renderer, which frees the render context before it lets go
/// of the core.
struct Core {
    offscreen: Offscreen,
    reader: EventReader,
    renderer: Arc<Renderer>,
    mpv: Arc<Mpv>,
    duration: Option<f64>,
}

/// The real engine. Its core is made by the first grab, which loads the file
/// straight at the wanted position.
struct Engine {
    path: String,
    extra: &'static [(&'static str, &'static str)],
    core: Option<Core>,
}

/// Takes frames off mpv's hands and reads its events until `first` has been
/// seen and playback has restarted after it.
///
/// mpv does not report the restart until the first new frame has been handed
/// to the renderer (`vo_wait_frame` in its `write_video`), so whatever is drawn
/// after this returns is the new picture, never the previous one.
fn settle(
    renderer: &Renderer,
    reader: &mut EventReader,
    first: &Event,
    deadline: Instant,
    stop: &AtomicBool,
) -> AppResult<()> {
    let mut begun = false;
    loop {
        if renderer.signal().frame_within(POLL) {
            renderer.skip();
        }
        loop {
            match reader.wait(0.0) {
                Event::Idle => break,
                Event::PlaybackRestart if begun => return Ok(()),
                Event::Failed(reason) => return Err(AppError::Player(reason)),
                Event::Shutdown => return Err(failed("the preview engine quit")),
                event => begun |= event == *first,
            }
        }
        if stop.load(Ordering::SeqCst) {
            return Err(turned_off());
        }
        if Instant::now() >= deadline {
            return Err(failed("the preview took too long"));
        }
    }
}

/// The size the video is shown at, after any rotation.
fn video_size(mpv: &Mpv) -> (u32, u32) {
    let read = |name| {
        mpv.get_string(name)
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let (width, height) = (read("video-params/dw"), read("video-params/dh"));
    if matches!(read("video-params/rotate"), 90 | 270) {
        (height, width)
    } else {
        (width, height)
    }
}

/// Keeps a position inside the file, a little short of its very end.
fn inside(seconds: f64, duration: Option<f64>) -> f64 {
    let end = duration.map_or(f64::MAX, |d| (d - 1.0).max(0.0));
    seconds.clamp(0.0, end)
}

impl Core {
    fn open(
        path: &str,
        extra: &[(&str, &str)],
        seconds: f64,
        deadline: Instant,
        stop: &AtomicBool,
    ) -> AppResult<Self> {
        let mpv = Mpv::preview(extra)?;
        let renderer = Renderer::new(Arc::clone(&mpv))?;
        let mut reader = mpv
            .event_reader()
            .ok_or_else(|| failed("already watching"))?;
        mpv.set("start", &format!("{seconds:.3}"))?;
        // Queued, so that this thread stays free to take the first frame.
        mpv.command_async(&["loadfile", path, "replace"])?;
        settle(&renderer, &mut reader, &Event::FileLoaded, deadline, stop)?;
        let (width, height) = video_size(&mpv);
        if width == 0 || height == 0 {
            return Err(failed("this file has no picture"));
        }
        let (width, height) = fit_size(width, height);
        Ok(Self {
            offscreen: Offscreen::new(&renderer, width, height)?,
            reader,
            renderer,
            duration: mpv.get_f64("duration").filter(|d| *d > 0.0),
            mpv,
        })
    }

    fn seek(&mut self, seconds: f64, deadline: Instant, stop: &AtomicBool) -> AppResult<()> {
        // Nothing left over from before may pass for the answer to this seek.
        while self.reader.wait(0.0) != Event::Idle {}
        let target = format!("{:.3}", inside(seconds, self.duration));
        self.mpv
            .command_async(&["seek", &target, "absolute+keyframes"])?;
        settle(
            &self.renderer,
            &mut self.reader,
            &Event::Seek,
            deadline,
            stop,
        )
    }

    fn capture(&self) -> AppResult<Frame> {
        let (width, height) = self.offscreen.size();
        Ok(Frame {
            width,
            height,
            rgba: self.offscreen.capture()?,
        })
    }
}

impl Grab for Engine {
    fn grab(&mut self, seconds: f64, deadline: Instant, stop: &AtomicBool) -> AppResult<Frame> {
        match &mut self.core {
            Some(core) => {
                core.seek(seconds, deadline, stop)?;
                core.capture()
            }
            None => {
                let core = Core::open(&self.path, self.extra, seconds, deadline, stop)?;
                self.core.insert(core).capture()
            }
        }
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod preview_tests;
