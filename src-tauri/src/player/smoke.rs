//! Debug builds only: plays through the real app and logs what happened.
//!
//! ```sh
//! POPCORN_DATA_DIR=/tmp/popcorn-data POPCORN_SMOKE_MEDIA=/folder/of/clips \
//!   cargo run
//! ```
//!
//! It never runs against the real data folder: without `POPCORN_DATA_DIR` it
//! refuses to start. The folder needs two or more clips, each longer than two
//! minutes. Add `POPCORN_FORCE_FALLBACK=1` to exercise the fallback window.
//! The app quits when it is done. `POPCORN_SMOKE_QUIT_PLAYING=app` or
//! `=window` instead quits, or closes the main window, during playback.

use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Listener, Manager};

use super::file_state::SyncKind;
use super::prefs::{PlayerPrefs, SubBackground, SubColor};
use super::segments::Mark;
use super::{choices, Player, PlayerHost};
use crate::db::queries;
use crate::error::{AppError, AppResult};
use crate::state::{unix_now, AppState};
use crate::{jobs, library, progress, settings};

const EVENTS: &[&str] = &[
    "player://state",
    "player://time",
    "player://tracks",
    "player://chapters",
    "player://segments",
    "player://ended",
    "player://error",
    "player://closed",
    "library://updated",
];

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("POPCORN_DATA_DIR").map(PathBuf::from)
}

pub fn start(app: &AppHandle) {
    let Some(media) = std::env::var_os("POPCORN_SMOKE_MEDIA").map(PathBuf::from) else {
        return;
    };
    if data_dir().is_none() {
        log::error!("smoke: set POPCORN_DATA_DIR to a scratch folder first");
        return;
    }
    for name in EVENTS {
        app.listen_any(*name, move |event| {
            log::info!("smoke event {name} {}", event.payload());
        });
    }
    let app = app.clone();
    thread::spawn(move || {
        match run(&app, media) {
            Ok(()) => log::info!("smoke: finished"),
            Err(error) => log::error!("smoke: {error}"),
        }
        app.exit(0);
    });
}

fn pause(millis: u64) {
    thread::sleep(Duration::from_millis(millis));
}

fn report(app: &AppHandle, label: &str) {
    let host = app.state::<PlayerHost>();
    let Some(session) = host.session() else {
        log::info!("smoke [{label}] no session");
        return;
    };
    let read = |name| session.mpv.get_string(name).unwrap_or_default();
    log::info!(
        "smoke [{label}] time={} pause={} hwdec={} video-out={} vo-drops={} avsync={}",
        read("time-pos"),
        read("pause"),
        read("hwdec-current"),
        read("current-vo"),
        read("frame-drop-count"),
        read("avsync"),
    );
    if let Some(surface) = session.surface() {
        log::info!("smoke [{label}] surface: {}", surface.describe(app));
    }
    {
        let (sender, receiver) = std::sync::mpsc::channel();
        let _ = app.run_on_main_thread(move || {
            let _ = sender.send(crate::platform::now_playing::describe());
        });
        if let Ok(text) = receiver.recv_timeout(Duration::from_secs(2)) {
            log::info!("smoke [{label}] now playing: {text}");
        }
    }
    log::info!("smoke [{label}] keeping the display awake: {}", awake());
}

/// Whether macOS currently holds our display-sleep assertion.
fn awake() -> bool {
    let ours = format!("pid {}(", std::process::id());
    std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "assertions"])
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.contains(&ours) && line.contains("PreventUserIdleDisplaySleep"))
        })
}

/// Presses keys in the fallback window, then closes it with Escape.
fn fallback_keys(app: &AppHandle) -> AppResult<()> {
    let host = app.state::<PlayerHost>();
    let surface = host.require()?.surface().ok_or(AppError::NotFound)?;
    for (code, characters, label) in [
        (49, c" ", "SPACE"),
        (49, c" ", "SPACE again"),
        (124, c"\u{f703}", "RIGHT"),
        (3, c"f", "f"),
        (46, c"m", "m"),
        (46, c"m", "m again"),
        (3, c"f", "f again"),
    ] {
        surface.press_key(app, code, characters);
        pause(900);
        log::info!("smoke: pressed {label}");
        report(app, label);
        let full = surface.is_window_fullscreen();
        log::info!("smoke: window full screen: {full}");
    }
    surface.press_key(app, 53, c"\x1b");
    pause(1500);
    log::info!(
        "smoke: after Escape, session open: {}, awake: {}",
        host.session().is_some(),
        awake()
    );
    Ok(())
}

fn stored(app: &AppHandle, label: &str, file_id: i64) -> AppResult<()> {
    let state = app.state::<AppState>();
    let db = state.db();
    let saved = progress::get(&db, file_id)?;
    let size: (Option<i64>, Option<i64>) = db.query_row(
        "SELECT width, height FROM files WHERE id = ?1",
        [file_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    log::info!("smoke [{label}] db file {file_id}: {saved:?} size={size:?}");
    Ok(())
}

/// Asks for a seek preview from another thread, as the UI does. `None` if
/// previews are not on offer.
fn ask_preview(app: &AppHandle, seconds: f64) -> Option<JoinHandle<()>> {
    let session = app.state::<PlayerHost>().session()?;
    let embedded = session.surface().is_some_and(|s| s.is_embedded());
    let Some(previews) = session.previews().filter(|_| embedded) else {
        log::info!("smoke: no previews (embedded: {embedded})");
        return None;
    };
    drop(session);
    Some(thread::spawn(move || {
        let asked = Instant::now();
        let result = previews.thumbnail(seconds, Duration::from_millis(1500));
        let took = asked.elapsed().as_millis();
        match result {
            Ok(frame) => log::info!(
                "smoke: preview at {seconds}s: {}x{} in {took} ms",
                frame.width,
                frame.height
            ),
            Err(error) => log::info!("smoke: preview at {seconds}s after {took} ms: {error}"),
        }
    }))
}

fn finished(preview: Option<JoinHandle<()>>) {
    if let Some(preview) = preview {
        // The thread only logs, so there is nothing to do with a failure.
        let _ = preview.join();
    }
}

fn properties(app: &AppHandle, label: &str) -> AppResult<()> {
    let session = app.state::<PlayerHost>().require()?;
    let read = |name| session.mpv.get_string(name).unwrap_or_default();
    log::info!(
        "smoke [{label}] aid={} sid={} sub-delay={} audio-delay={} sub-color={} sub-border-style={} sub-scale={} margin-offset={}",
        read("aid"),
        read("sid"),
        read("sub-delay"),
        read("audio-delay"),
        read("sub-color"),
        read("sub-border-style"),
        read("sub-scale"),
        read("sub-margin-y-offset"),
    );
    Ok(())
}

/// The user's choices, previews and finishing, through the real host.
fn features(app: &AppHandle, first: i64, second: i64) -> AppResult<()> {
    let host = app.state::<PlayerHost>();
    log::info!("smoke: features");
    let opened = host.open(app, first, Some(20.0), false)?;
    pause(2500);
    log::info!("smoke: next episode {:?}", opened.item.next);
    properties(app, "as opened")?;

    let mut prefs = opened.prefs.clone();
    prefs.subtitle_style.color = SubColor::Yellow;
    prefs.subtitle_style.background = SubBackground::Box;
    prefs.subtitle_style.size = 130;
    host.set_prefs(app, prefs)?;
    let session = host.require()?;
    session.choose_audio(app, 2)?;
    session.choose_subtitle(app, Some(2))?;
    session.set_sync(SyncKind::Sub, 0.5)?;
    session.set_sync(SyncKind::Audio, -0.2)?;
    session.mpv.set_subtitle_lift(0.2)?;
    pause(1500);
    let title = opened.item.title_id;
    {
        let state = app.state::<AppState>();
        let db = state.db();
        log::info!(
            "smoke: saved choice {:?}",
            choices::load_choice(&db, title)?
        );
        log::info!("smoke: saved sync {:?}", choices::load_file(&db, first)?);
    }
    properties(app, "changed")?;

    // Marks, which arrive as new segments.
    session.mpv.seek(12.0, false)?;
    pause(800);
    session.set_marker(app, Mark::IntroStart)?;
    session.mpv.seek(40.0, false)?;
    pause(800);
    session.set_marker(app, Mark::IntroEnd)?;
    pause(800);
    session.set_marker(app, Mark::Clear)?;
    pause(800);
    drop(session);

    // A change right before switching must still be saved.
    host.require()?.set_sync(SyncKind::Sub, 0.7)?;
    log::info!("smoke: two previews while playing");
    finished(ask_preview(app, 60.0));
    finished(ask_preview(app, 100.0));
    report(app, "after previews");

    log::info!("smoke: switching while a preview is loading, finishing the old file");
    let preview = ask_preview(app, 130.0);
    let opened = host.open(app, second, None, true)?;
    finished(preview);
    pause(2500);
    stored(app, "finished by switching", first)?;
    log::info!(
        "smoke: sync saved on close {:?}",
        choices::load_file(&app.state::<AppState>().db(), first)?
    );
    log::info!("smoke: next episode opens with sync {:?}", opened.sync);
    properties(app, "next episode, choices applied")?;

    log::info!("smoke: closing while a preview is loading");
    let preview = ask_preview(app, 90.0);
    host.close(app);
    finished(preview);
    pause(500);

    log::info!("smoke: reopening the first file");
    host.open(app, first, None, false)?;
    pause(2000);
    properties(app, "reopened with saved sync")?;
    host.close(app);

    // Back to how things were for the checks that follow, which also keeps
    // their measurements comparable with earlier versions.
    host.set_prefs(app, PlayerPrefs::default())?;
    let state = app.state::<AppState>();
    let db = state.db();
    db.execute_batch("DELETE FROM title_tracks; DELETE FROM file_playback;")?;
    for id in [first, second] {
        progress::set_watched(&db, id, false, 1)?;
    }
    progress::save(&db, second, 65.0, Some(150.0), 1)?;
    Ok(())
}

fn run(app: &AppHandle, media: PathBuf) -> AppResult<()> {
    let state = app.state::<AppState>();
    let folder = media.to_str().ok_or(AppError::FolderUnavailable)?;
    settings::set(&state.db(), settings::MEDIA_FOLDER, folder)?;
    let walk = library::scan::walk(&media, |_| {})?;
    state.with_db(|db| library::scan::apply(db, walk, unix_now()))?;
    jobs::start_scan(app);
    let files: Vec<i64> = {
        let db = state.db();
        let mut statement = db.prepare("SELECT id FROM files WHERE missing = 0 ORDER BY path")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let [first, second, ..] = files[..] else {
        return Err(AppError::NotFound);
    };
    // A resume point that must survive opening and an immediate close.
    progress::save(&state.db(), second, 65.0, Some(150.0), 1)?;
    pause(1500);

    // Let the video show through, as the real UI does while playing.
    if let Some(window) = app.get_webview_window("main") {
        window.eval(
            "document.documentElement.classList.add('playing');\
             for (const e of [document.documentElement, document.body]) \
             e.style.background = 'transparent';",
        )?;
    }
    features(app, first, second)?;
    let host = app.state::<PlayerHost>();

    let opened = host.open(app, second, Some(65.0), false)?;
    host.close(app);
    log::info!("smoke: closed at once, embedded={}", opened.embedded);
    stored(app, "after instant close", second)?;
    queries::playback_item(&state.db(), second)?;

    host.open(app, first, None, false)?;
    pause(7500);
    report(app, "playing 7.5s");
    stored(app, "periodic save", first)?;
    let mpv = host.require()?.mpv.clone();
    mpv.toggle_pause()?;
    pause(700);
    stored(app, "saved on pause", first)?;
    report(app, "paused");
    mpv.seek(80.0, false)?;
    pause(700);
    stored(app, "saved on seek", first)?;
    mpv.toggle_pause()?;
    pause(1500);
    drop(mpv);

    log::info!("smoke: switching while playing");
    host.open(app, second, Some(100.0), false)?;
    pause(2500);
    report(app, "second file");
    stored(app, "old file after switch", first)?;
    stored(app, "new file", second)?;

    // To the end, for ended and watched.
    host.require()?.mpv.seek(147.0, false)?;
    pause(5000);
    report(app, "at end");
    stored(app, "watched at end", second)?;

    log::info!("smoke: reopening after the end");
    host.open(app, second, None, false)?;
    pause(2000);
    report(app, "reopened");

    let window = app.get_webview_window("main").ok_or(AppError::NotFound)?;
    if opened.embedded {
        let size = window.inner_size()?;
        window.set_size(tauri::PhysicalSize::new(
            size.width - 200,
            size.height - 100,
        ))?;
        pause(1500);
        report(app, "after resize");
    }
    if !opened.embedded {
        fallback_keys(app)?;
        host.open(app, second, None, false)?;
    }
    if let Ok(how) = std::env::var("POPCORN_SMOKE_QUIT_PLAYING") {
        // Leave mid-playback, before the first periodic save: only the quit
        // and window hooks can store this position.
        host.open(app, first, Some(30.0), false)?;
        pause(2000);
        stored(app, "before quit", first)?;
        // Quit with a preview still on its way.
        let _loading = ask_preview(app, 100.0);
        pause(5);
        if how == "window" {
            window.close()?;
            pause(3000);
        }
        return Ok(());
    }
    // Leave it on screen long enough to be inspected from outside.
    pause(
        std::env::var("POPCORN_SMOKE_HOLD_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1000,
    );
    report(app, "after hold");
    host.close(app);
    report(app, "closed");
    stored(app, "final", first)?;
    pause(1000);
    pause(
        std::env::var("POPCORN_SMOKE_LINGER_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1000,
    );
    let cycles = std::env::var("POPCORN_SMOKE_CYCLES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if cycles > 0 {
        for _ in 0..cycles {
            host.open(app, first, None, false)?;
            pause(2000);
            host.close(app);
            pause(500);
        }
        log::info!("smoke: cycles done");
        pause(20_000);
    }
    Ok(())
}
