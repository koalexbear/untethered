//! Performance budgets (ROADMAP S6): timing marks for
//! `scripts/qa_performance.py`, which measures release builds. They go to
//! the file `UNTETHERED_QA_PERF` names, or else to the QA event log
//! `UNTETHERED_QA_EVENTS` names (engine/qa.rs), one JSON object per line,
//! release builds included. The script sets only the first: the event log
//! writes every synced event, which would skew what it measures.
//!
//! - `{"kind":"perf","stage":"rooms","rooms":n}`: the room list's size, each
//!   time it changes (the first is the list showing);
//! - `{"kind":"perf","stage":"open","room":id}`: a room was opened;
//! - `{"kind":"perf","stage":"timeline","room":id,"messages":n}`: the update
//!   that gives the room opened last its first messages (or tells it has
//!   none); the frame that draws them follows it;
//! - `{"kind":"perf","stage":"history","room":id,"messages":n,"start":bool}`:
//!   after that, each time that room's loaded history grows or shrinks
//!   (`start`: its beginning is loaded).
//!
//! Each also has `ms`, the time since `main` started, `at`, the Unix time in
//! milliseconds, which the script compares with when it launched the
//! process, and on Linux `cpu_ms`, the CPU time the process has used.
//!
//! Two hooks make a deliberate regression, so the script can prove its
//! budgets fail (`qa_performance.py --regress`):
//! `UNTETHERED_QA_BALLAST_MB` keeps that much memory allocated and written
//! for the whole run, and `UNTETHERED_QA_START_DELAY_MS` holds `main` that
//! long before the app starts: busy on the CPU on Linux (so it costs that
//! much CPU time however loaded the machine is), asleep elsewhere.

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use serde_json::{Value, json};
    use std::{
        path::PathBuf,
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Instant, SystemTime, UNIX_EPOCH},
    };

    static STARTED: OnceLock<Instant> = OnceLock::new();
    static LOG: OnceLock<Option<PathBuf>> = OnceLock::new();
    /// The room list's size last noted.
    static ROOMS: AtomicUsize = AtomicUsize::new(0);
    /// The room opened last, whether its timeline has shown, and how many
    /// messages it had when last noted.
    static OPEN: Mutex<Option<(String, bool, usize)>> = Mutex::new(None);

    fn log() -> Option<&'static PathBuf> {
        LOG.get_or_init(|| {
            ["UNTETHERED_QA_PERF", "UNTETHERED_QA_EVENTS"]
                .into_iter()
                .find_map(|name| std::env::var_os(name).filter(|p| !p.is_empty()))
                .map(Into::into)
        })
        .as_ref()
    }

    fn number(name: &str) -> u64 {
        std::env::var(name)
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    }

    /// At the top of `main`: the clock `ms` counts from, and the regression
    /// hooks.
    pub fn start() {
        STARTED.get_or_init(Instant::now);
        let ballast = number("UNTETHERED_QA_BALLAST_MB");
        if ballast > 0 {
            // Written, so every page is resident; kept for the whole run.
            let size = usize::try_from(ballast << 20).unwrap_or(usize::MAX);
            let kept: &'static mut [u8] = vec![0x5a_u8; size].leak();
            std::hint::black_box(kept);
        }
        let delay = number("UNTETHERED_QA_START_DELAY_MS");
        if delay > 0 {
            hold(delay as f64);
        }
    }

    /// The CPU time this process has used, in milliseconds.
    #[cfg(target_os = "linux")]
    fn cpu_ms() -> Option<f64> {
        // SAFETY: getrusage only writes the struct it is given.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            (libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0).then_some(usage)?
        };
        let ms = |t: libc::timeval| t.tv_sec as f64 * 1000.0 + t.tv_usec as f64 / 1000.0;
        Some(ms(usage.ru_utime) + ms(usage.ru_stime))
    }
    #[cfg(not(target_os = "linux"))]
    fn cpu_ms() -> Option<f64> {
        None
    }

    fn hold(ms: f64) {
        match cpu_ms() {
            Some(from) => {
                // Nothing else runs yet: the process's CPU time is ours.
                while cpu_ms().is_some_and(|now| now - from < ms) {
                    std::hint::spin_loop();
                }
            }
            None => std::thread::sleep(std::time::Duration::from_secs_f64(ms / 1000.0)),
        }
    }

    fn note(stage: &str, mut entry: Value) {
        let Some(path) = log() else {
            return;
        };
        let started = STARTED.get_or_init(Instant::now);
        entry["kind"] = "perf".into();
        entry["stage"] = stage.into();
        entry["ms"] = (started.elapsed().as_secs_f64() * 1000.0).round().into();
        entry["at"] = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
            .into();
        if let Some(cpu) = cpu_ms() {
            entry["cpu_ms"] = cpu.round().into();
        }
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{entry}");
        }
    }

    pub fn rooms(count: usize) {
        if log().is_some() && count > 0 && ROOMS.swap(count, Ordering::Relaxed) != count {
            note("rooms", json!({ "rooms": count }));
        }
    }

    pub fn opened(room: &str) {
        if log().is_none() || room.is_empty() {
            return;
        }
        if let Ok(mut open) = OPEN.lock() {
            *open = Some((room.to_owned(), false, 0));
        }
        note("open", json!({ "room": room }));
    }

    pub fn timeline(room: &str, messages: usize, start_reached: bool) {
        if log().is_none() || (messages == 0 && !start_reached) {
            return;
        }
        let Ok(mut open) = OPEN.lock() else {
            return;
        };
        let Some((_, shown, noted)) = open.as_mut().filter(|(id, ..)| id == room) else {
            return;
        };
        let stage = if !*shown {
            "timeline"
        } else if *noted != messages {
            "history"
        } else {
            return;
        };
        *shown = true;
        *noted = messages;
        drop(open);
        let entry = json!({ "room": room, "messages": messages, "start": start_reached });
        note(stage, entry);
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    pub fn start() {}
    pub fn rooms(_: usize) {}
    pub fn opened(_: &str) {}
    pub fn timeline(_: &str, _: usize, _: bool) {}
}

pub use imp::{opened, rooms, start, timeline};
