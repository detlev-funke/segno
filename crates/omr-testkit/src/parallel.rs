//! Runs the cases of all tests at once, but never more than the processor has cores.

use std::cell::RefCell;
use std::sync::{Condvar, Mutex};

static RUNNING: Mutex<usize> = Mutex::new(0);
static FREE: Condvar = Condvar::new();

thread_local! {
    /// Output of the case that runs in this thread.
    static OUTPUT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Gives its place to the next case, also after a panic.
struct Place;

impl Place {
    fn wait() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let running = RUNNING.lock().unwrap();
        let mut running = FREE.wait_while(running, |n| *n >= cores).unwrap();
        *running += 1;
        Self
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap() -= 1;
        FREE.notify_one();
    }
}

/// Results in the order of the cases. What a case prints with [`println!`](crate::println) stays together.
pub fn parallel<T: Send, R: Send>(cases: impl IntoIterator<Item = T>, run: impl Fn(T) -> R + Sync) -> Vec<R> {
    let run = |case: T, _place: Place| {
        OUTPUT.set(Some(String::new()));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(case)));
        std::print!("{}", OUTPUT.take().unwrap_or_default());
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    };
    let run = &run;
    std::thread::scope(|scope| {
        // Only threads that have a place are started: each one keeps memory of its own.
        let start = |c: T| {
            let place = Place::wait();
            scope.spawn(move || run(c, place))
        };
        let all: Vec<_> = cases.into_iter().map(start).collect();
        let finish = |t: std::thread::ScopedJoinHandle<R>| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        all.into_iter().map(finish).collect()
    })
}

/// Use [`println!`](crate::println).
pub fn print_line(line: std::fmt::Arguments) {
    OUTPUT.with_borrow_mut(|output| match output {
        Some(text) => *text += &format!("{line}\n"),
        None => std::println!("{line}"),
    });
}

/// Like the one of the standard library, but keeps the lines of each case of [`parallel`] together.
#[macro_export]
macro_rules! println {
    ($($text:tt)*) => { $crate::parallel::print_line(format_args!($($text)*)) };
}

#[cfg(test)]
mod tests {
    use super::parallel;

    #[test]
    fn results_keep_their_order() {
        assert_eq!(parallel(0..50, |n| 2 * n), (0..50).map(|n| 2 * n).collect::<Vec<_>>());
    }

    #[test]
    #[should_panic(expected = "case 3")]
    fn panics_are_passed_on() {
        parallel(0..9, |n| assert!(n != 3, "case {n}"));
    }
}
