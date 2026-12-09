//! The pure state machine behind the interactive preview.
//!
//! It owns the hot-reload debounce, build progress, report triggers, and the
//! screenshot capture retry policy. Feed [`SessionEvent`]s in order and
//! execute the returned [`Action`]s; report parse and write results back
//! through the `note_*` methods.
use super::config::SessionConfig;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

/// Per-frame facts the adapter observes. The machine adds its own parse
/// error knowledge on top.
#[derive(Clone, Debug, Default)]
pub struct TickFacts {
    /// A build is ready and no inspection error is active.
    pub ready: bool,
    /// A build is ready and the active generation is present.
    pub ready_active: bool,
    /// A build failed or an inspection error is active.
    pub failed: bool,
    /// Build failure message, when one exists.
    pub failure: Option<String>,
    /// The window resolution matches the captured image.
    pub window_matches: bool,
    /// The screenshot file is at least as new as the capture start.
    pub capture_saved: bool,
}

/// Adapter-facing input events. No engine types, no raw keycodes.
#[derive(Clone, Debug)]
pub enum SessionEvent {
    /// Recipe file mtime poll, once per frame.
    FileModified(Option<SystemTime>),
    /// F5 or any other manual reload request.
    ReloadRequested,
    /// The screenshot observer delivered a frame.
    Captured {
        epoch: u64,
        width: u32,
        height: u32,
        coverage: f32,
    },
    /// One rendered frame with the current observations.
    Tick(TickFacts),
}

/// Session exit code, independent of any engine's exit type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Success,
    Failure,
}

/// Actions the adapter must execute.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Read, parse, and submit the recipe through the backend.
    SubmitRecipe,
    /// Print the console build report once.
    ReportReady,
    /// Print the console failure report once.
    ReportFailed(String),
    /// Spawn a screenshot request against the capture target.
    RequestCapture {
        path: PathBuf,
        epoch: u64,
    },
    /// The captured frame was accepted; report its measurements.
    CaptureCompleted {
        width: u32,
        height: u32,
        coverage: f32,
    },
    /// The accepted frame is non-blank; save it to disk.
    SaveCapture,
    /// The frame was blank or mismatched; try again.
    RetryCapture,
    /// Write the JSON capture report and exit.
    WriteCaptureReport,
    /// Every attempt gave a blank or mismatched frame. A failure exit follows.
    CaptureRejected {
        width: u32,
        height: u32,
        coverage: f32,
    },
    /// The capture did not complete in the permitted time. A failure exit follows.
    CaptureTimedOut,
    Exit(Exit),
}

#[derive(Debug)]
pub struct SessionStateMachine {
    // hot reload
    last_mtime: Option<SystemTime>,
    applied_modified: Option<SystemTime>,
    pending_since: Option<Instant>,
    reload_requested: bool,
    // submission / reporting
    parse_error: Option<String>,
    reported: bool,
    // progress
    ready_frames: u32,
    failed_frames: u32,
    // capture
    captured: bool,
    capture_pending: bool,
    capture_attempts: u8,
    capture_epoch: u64,
    capture_started: Option<SystemTime>,
    coverage: f32,
    image_width: u32,
    image_height: u32,
}

impl Default for SessionStateMachine {
    fn default() -> Self {
        Self {
            last_mtime: None,
            applied_modified: None,
            pending_since: None,
            reload_requested: false,
            parse_error: None,
            reported: false,
            ready_frames: 0,
            failed_frames: 0,
            captured: false,
            capture_pending: false,
            capture_attempts: 0,
            capture_epoch: 0,
            capture_started: None,
            coverage: 0.0,
            image_width: 0,
            image_height: 0,
        }
    }
}

impl SessionStateMachine {
    /// A fresh machine that submits the recipe on its first tick.
    pub fn new() -> Self {
        Self {
            reload_requested: true,
            ..Self::default()
        }
    }

    pub fn parse_error(&self) -> Option<&str> {
        self.parse_error.as_deref()
    }

    pub fn reported(&self) -> bool {
        self.reported
    }

    /// Marks the console report as printed without a build report (e.g. an
    /// inspection error was reported instead).
    pub fn mark_reported(&mut self) {
        self.reported = true;
    }

    pub fn capture_started(&self) -> Option<SystemTime> {
        self.capture_started
    }

    pub fn image_width(&self) -> u32 {
        self.image_width
    }

    pub fn image_height(&self) -> u32 {
        self.image_height
    }

    pub fn capture_attempts(&self) -> u8 {
        self.capture_attempts
    }

    /// Processes one event at `now` and returns the actions to execute.
    pub fn on_event(
        &mut self,
        cfg: &SessionConfig,
        now: Instant,
        event: SessionEvent,
    ) -> Vec<Action> {
        match event {
            SessionEvent::FileModified(mtime) => {
                self.last_mtime = mtime;
                if cfg.watch && mtime != self.applied_modified {
                    self.applied_modified = mtime;
                    self.pending_since = Some(now);
                }
                Vec::new()
            }
            SessionEvent::ReloadRequested => {
                self.reload_requested = true;
                Vec::new()
            }
            SessionEvent::Captured {
                epoch,
                width,
                height,
                coverage,
            } => {
                let mut actions = Vec::new();
                if epoch != self.capture_epoch || self.parse_error.is_some() {
                    return actions;
                }
                self.image_width = width;
                self.image_height = height;
                self.coverage = coverage;
                self.captured = true;
                self.capture_pending = false;
                actions.push(Action::CaptureCompleted {
                    width,
                    height,
                    coverage,
                });
                if coverage >= cfg.min_coverage() {
                    actions.push(Action::SaveCapture);
                }
                actions
            }
            SessionEvent::Tick(facts) => self.on_tick(cfg, now, facts),
        }
    }

    /// Reports the outcome of the adapter's recipe read and parse.
    pub fn note_parse_result(&mut self, error: Option<String>) {
        if let Some(error) = error {
            self.parse_error = Some(error);
            return;
        }
        self.parse_error = None;
        self.reported = false;
        self.ready_frames = 0;
        self.failed_frames = 0;
        self.captured = false;
    }

    /// Reports the outcome of the JSON capture report write.
    pub fn note_report_result(&mut self, result: Result<(), String>) -> Vec<Action> {
        match result {
            Ok(()) => vec![Action::Exit(Exit::Success)],
            Err(_) => vec![Action::Exit(Exit::Failure)],
        }
    }

    fn on_tick(&mut self, cfg: &SessionConfig, now: Instant, facts: TickFacts) -> Vec<Action> {
        let mut actions = Vec::new();
        let parse_error = self.parse_error.is_some();
        let ready = facts.ready && !parse_error;
        let failed = facts.failed || parse_error;
        let ready_active = facts.ready_active && !parse_error;

        // Hot reload runs first each frame.
        let due = self.reload_requested
            || self
                .pending_since
                .is_some_and(|since| now.duration_since(since) >= cfg.debounce);
        if due {
            self.reload_requested = false;
            self.pending_since = None;
            self.applied_modified = self.last_mtime;
            self.reset_submission();
            actions.push(Action::SubmitRecipe);
        }

        // Console report runs next.
        if ready_active && !self.reported {
            self.reported = true;
            actions.push(Action::ReportReady);
        } else if !ready
            && !self.reported
            && let Some(error) = &facts.failure
        {
            self.reported = true;
            actions.push(Action::ReportFailed(error.clone()));
        }

        // Capture/exit logic mirrors the original capture system order.
        if ready {
            self.ready_frames += 1;
        }
        if failed && cfg.finish() && !ready {
            // Exiting on the same frame the window opens hangs the macOS event loop.
            self.failed_frames += 1;
            if self.failed_frames > cfg.failed_frame_limit() {
                actions.push(Action::Exit(Exit::Failure));
            }
            return actions;
        }
        if self.reported && ready && cfg.once && cfg.capture.is_none() && self.ready_frames > 2 {
            actions.push(Action::Exit(Exit::Success));
            return actions;
        }
        if let Some(capture) = &cfg.capture
            && ready
            && self.ready_frames >= capture.ready_frames
            && !self.captured
            && !self.capture_pending
        {
            self.capture_pending = true;
            self.capture_attempts += 1;
            self.capture_epoch = self.capture_epoch.saturating_add(1);
            let epoch = self.capture_epoch;
            self.capture_started = Some(SystemTime::now());
            actions.push(Action::RequestCapture {
                path: capture.path.clone(),
                epoch,
            });
        }
        if self.captured && ready {
            if facts.capture_saved && facts.window_matches && self.coverage >= cfg.min_coverage() {
                actions.push(Action::WriteCaptureReport);
            } else if !facts.window_matches || self.coverage < cfg.min_coverage() {
                if self.capture_attempts < cfg.max_attempts() {
                    self.captured = false;
                    self.ready_frames = 0;
                    actions.push(Action::RetryCapture);
                } else {
                    actions.push(Action::CaptureRejected {
                        width: self.image_width,
                        height: self.image_height,
                        coverage: self.coverage,
                    });
                    actions.push(Action::Exit(Exit::Failure));
                }
            }
        }
        if cfg.capture.is_some() && now.duration_since(cfg.started) > cfg.timeout() {
            actions.push(Action::CaptureTimedOut);
            actions.push(Action::Exit(Exit::Failure));
        }
        actions
    }

    fn reset_submission(&mut self) {
        self.capture_epoch = self.capture_epoch.saturating_add(1);
        self.capture_pending = false;
        self.capture_attempts = 0;
        self.capture_started = None;
        self.captured = false;
        self.ready_frames = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::config::CaptureConfig;
    use std::time::Duration;

    fn cfg(watch: bool, once: bool, capture: Option<CaptureConfig>) -> SessionConfig {
        SessionConfig {
            recipe_path: PathBuf::from("human.json"),
            watch,
            debounce: Duration::from_millis(200),
            once,
            capture,
            started: Instant::now(),
        }
    }

    fn screenshot() -> CaptureConfig {
        CaptureConfig {
            path: PathBuf::from("shot.png"),
            ready_frames: 45,
            max_attempts: 4,
            min_coverage: 0.08,
            timeout: Duration::from_secs(90),
            failed_frame_limit: 8,
        }
    }

    fn ready_facts() -> TickFacts {
        TickFacts {
            ready: true,
            ready_active: true,
            ..TickFacts::default()
        }
    }

    fn collect_actions(actions: Vec<Action>, exit: &mut Option<Exit>) {
        for action in actions {
            if let Action::Exit(code) = action {
                *exit = Some(code);
            }
        }
    }

    #[test]
    fn watch_debounces_file_changes() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(true, false, None);
        let t0 = Instant::now();
        let mtime = SystemTime::now();
        assert!(
            machine
                .on_event(&cfg, t0, SessionEvent::FileModified(Some(mtime)))
                .is_empty()
        );
        // Not yet due at 100ms.
        let actions = machine.on_event(
            &cfg,
            t0 + Duration::from_millis(100),
            SessionEvent::Tick(TickFacts::default()),
        );
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, Action::SubmitRecipe))
        );
        // Due at 200ms.
        let actions = machine.on_event(
            &cfg,
            t0 + Duration::from_millis(200),
            SessionEvent::Tick(TickFacts::default()),
        );
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SubmitRecipe))
        );
    }

    #[test]
    fn manual_reload_is_immediate() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, false, None);
        let t0 = Instant::now();
        assert!(
            machine
                .on_event(&cfg, t0, SessionEvent::ReloadRequested)
                .is_empty()
        );
        let actions = machine.on_event(&cfg, t0, SessionEvent::Tick(TickFacts::default()));
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SubmitRecipe))
        );
    }

    #[test]
    fn new_machine_submits_on_first_tick() {
        let mut machine = SessionStateMachine::new();
        let cfg = cfg(false, false, None);
        let actions = machine.on_event(
            &cfg,
            Instant::now(),
            SessionEvent::Tick(TickFacts::default()),
        );
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SubmitRecipe))
        );
    }

    #[test]
    fn once_mode_exits_after_ready_frames() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, true, None);
        let t0 = Instant::now();
        let mut exit = None;
        for frame in 0..10 {
            let actions = machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * frame),
                SessionEvent::Tick(ready_facts()),
            );
            collect_actions(actions, &mut exit);
        }
        assert_eq!(
            exit,
            Some(Exit::Success),
            "once mode should exit after the ready report"
        );
    }

    #[test]
    fn parse_error_blocks_once_success_and_exits_failed() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, true, None);
        machine.note_parse_result(Some("bad recipe".into()));
        let t0 = Instant::now();
        let mut exit = None;
        for frame in 0..10 {
            let actions = machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * frame),
                SessionEvent::Tick(ready_facts()),
            );
            collect_actions(actions, &mut exit);
        }
        // A parse error counts as failed; once mode gives up after the limit,
        // but it must never exit successfully.
        assert_eq!(exit, Some(Exit::Failure));
    }

    #[test]
    fn failed_build_exits_after_frame_limit() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, true, None);
        let facts = TickFacts {
            failed: true,
            failure: Some("boom".into()),
            ..TickFacts::default()
        };
        let t0 = Instant::now();
        let mut exit = None;
        for frame in 0..10 {
            let actions = machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * frame),
                SessionEvent::Tick(facts.clone()),
            );
            collect_actions(actions, &mut exit);
        }
        assert_eq!(exit, Some(Exit::Failure));
    }

    #[test]
    fn capture_starts_after_ready_frames() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, false, Some(screenshot()));
        let t0 = Instant::now();
        let mut requested = false;
        for frame in 0..50 {
            let actions = machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * frame),
                SessionEvent::Tick(ready_facts()),
            );
            if actions
                .iter()
                .any(|action| matches!(action, Action::RequestCapture { .. }))
            {
                requested = true;
            }
        }
        assert!(
            requested,
            "capture should start once ready frames reach the limit"
        );
    }

    #[test]
    fn good_capture_writes_report_and_exits() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, false, Some(screenshot()));
        let t0 = Instant::now();
        for frame in 0..45 {
            machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * frame),
                SessionEvent::Tick(ready_facts()),
            );
        }
        let epoch = machine.capture_epoch;
        let actions = machine.on_event(
            &cfg,
            t0 + Duration::from_millis(16 * 45),
            SessionEvent::Captured {
                epoch,
                width: 1280,
                height: 900,
                coverage: 0.5,
            },
        );
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SaveCapture))
        );
        let facts = TickFacts {
            window_matches: true,
            capture_saved: true,
            ..ready_facts()
        };
        let actions = machine.on_event(
            &cfg,
            t0 + Duration::from_millis(16 * 46),
            SessionEvent::Tick(facts),
        );
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::WriteCaptureReport))
        );
        assert_eq!(
            machine.note_report_result(Ok(())),
            vec![Action::Exit(Exit::Success)]
        );
    }

    #[test]
    fn blank_capture_retries_until_attempts_exhausted() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, false, Some(screenshot()));
        let t0 = Instant::now();
        let mut exit = None;
        let mut rejected = Vec::new();
        for _attempt in 0..4 {
            for frame in 0..45 {
                let actions = machine.on_event(
                    &cfg,
                    t0 + Duration::from_millis(16 * frame),
                    SessionEvent::Tick(ready_facts()),
                );
                collect_actions(actions, &mut exit);
            }
            let epoch = machine.capture_epoch;
            machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * 45),
                SessionEvent::Captured {
                    epoch,
                    width: 1280,
                    height: 900,
                    coverage: 0.0,
                },
            );
            let actions = machine.on_event(
                &cfg,
                t0 + Duration::from_millis(16 * 46),
                SessionEvent::Tick(ready_facts()),
            );
            rejected.extend(
                actions
                    .iter()
                    .filter(|action| matches!(action, Action::CaptureRejected { .. }))
                    .cloned(),
            );
            collect_actions(actions, &mut exit);
        }
        assert_eq!(
            exit,
            Some(Exit::Failure),
            "blank captures should give up after max attempts"
        );
        // The adapter prints the reason from this action before it exits.
        assert_eq!(
            rejected,
            vec![Action::CaptureRejected {
                width: 1280,
                height: 900,
                coverage: 0.0,
            }]
        );
    }

    #[test]
    fn stale_capture_is_discarded() {
        let mut machine = SessionStateMachine::default();
        let cfg = cfg(false, false, Some(screenshot()));
        let now = Instant::now();
        machine.on_event(&cfg, now, SessionEvent::ReloadRequested);
        machine.on_event(&cfg, now, SessionEvent::Tick(ready_facts()));
        let epoch = machine.capture_epoch;
        let actions = machine.on_event(
            &cfg,
            now,
            SessionEvent::Captured {
                epoch: epoch - 1,
                width: 10,
                height: 10,
                coverage: 1.0,
            },
        );
        assert!(actions.is_empty());
        assert!(!machine.captured);
    }

    #[test]
    fn capture_times_out() {
        let mut machine = SessionStateMachine::default();
        let cfg = SessionConfig {
            started: Instant::now() - Duration::from_secs(91),
            ..cfg(false, false, Some(screenshot()))
        };
        let actions = machine.on_event(
            &cfg,
            Instant::now(),
            SessionEvent::Tick(TickFacts::default()),
        );
        assert_eq!(
            actions,
            vec![Action::CaptureTimedOut, Action::Exit(Exit::Failure)],
            "the reason must come before the exit"
        );
    }
}
