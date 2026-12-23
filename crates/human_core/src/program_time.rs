//! The time that this process spends in Infinite Props programs.
//!
//! The programs run in a runtime of their own, on several threads at once. A benchmark reads this
//! time to tell the runtime from the code around it.
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// What the programs took since the process began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgramTime {
    /// The time in which at least one program ran.
    pub wall: Duration,
    /// The time of all programs, one after the other.
    pub total: Duration,
    pub runs: u32,
}

struct Watch {
    time: ProgramTime,
    running: u32,
    /// When the first of the running programs began.
    since: Option<Instant>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    time: ProgramTime {
        wall: Duration::ZERO,
        total: Duration::ZERO,
        runs: 0,
    },
    running: 0,
    since: None,
});

/// Run a program and count its time.
pub fn timed<T>(program: impl FnOnce() -> T) -> T {
    /// Counts also when the program panics.
    struct Run(Instant);
    impl Drop for Run {
        fn drop(&mut self) {
            let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
            watch.time.total += self.0.elapsed();
            watch.time.runs += 1;
            watch.running -= 1;
            if watch.running == 0
                && let Some(since) = watch.since.take()
            {
                watch.time.wall += since.elapsed();
            }
        }
    }
    let run = {
        let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        watch.running += 1;
        watch.since.get_or_insert(now);
        Run(now)
    };
    let result = program();
    drop(run);
    result
}

/// What the programs took so far. A program that still runs does not count yet.
pub fn spent() -> ProgramTime {
    WATCH.lock().unwrap_or_else(PoisonError::into_inner).time
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_at_the_same_time_share_the_wall_time() {
        let before = spent();
        let nap = || timed(|| std::thread::sleep(Duration::from_millis(40)));
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(nap);
            }
        });
        let after = spent();
        assert_eq!(after.runs, before.runs + 3);
        let (wall, total) = (after.wall - before.wall, after.total - before.total);
        assert!(total >= Duration::from_millis(120), "{total:?}");
        assert!(
            wall >= Duration::from_millis(40) && wall <= total,
            "{wall:?}"
        );
    }
}
