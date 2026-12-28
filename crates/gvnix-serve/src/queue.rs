//! The commands that wait for a place (owner 2026-12-28). A browser has six connections to a
//! server for all its tabs, so one that waits must not hold one: the page asks again, with the
//! ticket it got, and its turn comes in the order of the first question.

use crate::run::Slot;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A page that has not asked for so long lets the others pass. It keeps its place: a browser
/// wakes the tabs in the background only once a minute.
const ASLEEP: Duration = Duration::from_secs(3);
/// And this long, it is gone.
const GONE: Duration = Duration::from_secs(150);

struct Waiting {
    ticket: String,
    asked: Instant,
}

#[derive(Default)]
pub struct Queue {
    running: Arc<AtomicUsize>,
    waiting: Mutex<Vec<Waiting>>,
}

pub enum Turn {
    Now(Slot),
    /// The ticket, and how many are before it.
    Later(String, usize),
    /// So many wait already.
    Full(usize),
}

impl Queue {
    pub fn ask(&self, ticket: Option<&str>, places: usize, most: usize) -> Turn {
        self.ask_at(ticket, places, most, Instant::now())
    }

    fn ask_at(&self, ticket: Option<&str>, places: usize, most: usize, now: Instant) -> Turn {
        let mut w = self.waiting.lock().unwrap_or_else(|p| p.into_inner());
        w.retain(|t| now.duration_since(t.asked) < GONE);
        let awake = |t: &&Waiting| now.duration_since(t.asked) < ASLEEP;
        let at = ticket.and_then(|t| w.iter().position(|x| x.ticket == t));
        let before = w[..at.unwrap_or(w.len())].iter().filter(awake).count();
        let free = places.saturating_sub(self.running.load(Ordering::SeqCst));
        if before < free
            && let Some(slot) = Slot::take(&self.running, places)
        {
            if let Some(i) = at {
                w.remove(i);
            }
            return Turn::Now(slot);
        }
        if let Some(i) = at {
            w[i].asked = now;
            return Turn::Later(w[i].ticket.clone(), before);
        }
        if before >= most {
            return Turn::Full(before);
        }
        let ticket = crate::crypto::token()[..16].to_string();
        w.push(Waiting {
            ticket: ticket.clone(),
            asked: now,
        });
        Turn::Later(ticket, before)
    }

    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    /// Its page does not want it any more; whether it was there.
    pub fn leave(&self, ticket: &str) -> bool {
        let mut w = self.waiting.lock().unwrap_or_else(|p| p.into_inner());
        let n = w.len();
        w.retain(|t| t.ticket != ticket);
        w.len() < n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(t: Turn) -> (String, usize) {
        match t {
            Turn::Later(t, n) => (t, n),
            Turn::Now(_) => panic!("it may run"),
            Turn::Full(_) => panic!("full"),
        }
    }

    #[test]
    fn those_who_wait_come_in_their_order() {
        let q = Queue::default();
        let t0 = Instant::now();
        let Turn::Now(first) = q.ask_at(None, 1, 2, t0) else {
            panic!("a free place")
        };
        let (a, before_a) = later(q.ask_at(None, 1, 2, t0));
        let (b, before_b) = later(q.ask_at(None, 1, 2, t0));
        assert_eq!((before_a, before_b), (0, 1));
        assert!(matches!(q.ask_at(None, 1, 2, t0), Turn::Full(2)));
        drop(first);
        // the second may not pass the first, and a new one neither
        assert_eq!(later(q.ask_at(Some(&b), 1, 2, t0)).1, 1);
        assert!(matches!(q.ask_at(None, 1, 2, t0), Turn::Full(2)));
        let Turn::Now(slot) = q.ask_at(Some(&a), 1, 2, t0) else {
            panic!("its turn")
        };
        assert_eq!(later(q.ask_at(Some(&b), 1, 2, t0)).1, 0);
        drop(slot);
        assert!(q.leave(&b) && !q.leave(&b));
        assert!(matches!(q.ask_at(None, 1, 2, t0), Turn::Now(_)));
    }

    #[test]
    fn a_page_that_sleeps_does_not_hold_up_the_others() {
        let q = Queue::default();
        let t0 = Instant::now();
        let Turn::Now(run) = q.ask_at(None, 1, 5, t0) else {
            panic!("a free place")
        };
        let (a, _) = later(q.ask_at(None, 1, 5, t0));
        let (b, _) = later(q.ask_at(None, 1, 5, t0));
        drop(run);
        let t1 = t0 + ASLEEP + Duration::from_secs(1);
        let Turn::Now(run) = q.ask_at(Some(&b), 1, 5, t1) else {
            panic!("the first sleeps")
        };
        // it is still the first of those who wait
        let (c, _) = later(q.ask_at(None, 1, 5, t1));
        assert_eq!(later(q.ask_at(Some(&a), 1, 5, t1)).1, 0);
        assert_eq!(later(q.ask_at(Some(&c), 1, 5, t1)).1, 1);
        drop(run);
        // and after a long time it is a new one
        let t2 = t1 + GONE;
        assert!(matches!(q.ask_at(Some(&a), 1, 5, t2), Turn::Now(_)));
        assert!(!q.leave(&a) && !q.leave(&c));
    }

    #[test]
    fn more_places_count_at_once_and_no_queue_refuses() {
        let q = Queue::default();
        let t = Instant::now();
        let _a = q.ask_at(None, 1, 0, t);
        assert!(matches!(q.ask_at(None, 1, 0, t), Turn::Full(0)));
        assert!(matches!(q.ask_at(None, 2, 0, t), Turn::Now(_)));
    }
}
