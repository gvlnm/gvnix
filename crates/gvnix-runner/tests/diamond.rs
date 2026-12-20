//! C4.8: diamonds get spill edges, and the multi-input helpers read through them.

mod support;
use std::time::Duration;
use support::*;

const T: Duration = Duration::from_secs(120);

#[test]
fn bounded_edges_deadlock_without_spill() {
    // the control: 64 chunks is far more than two 16-message channels hold
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        run(
            &bounded_plan(dir.path()),
            64,
            JoinMode::DrainLeftFirst,
            Duration::from_secs(2)
        ),
        None,
        "the test graph must deadlock with bounded edges, or it proves nothing"
    );
}

#[test]
fn drain_left_first_finishes_with_spill_edges() {
    let dir = tempfile::tempdir().unwrap();
    let n = 64 * (super_lines());
    let seen = run(&spill_plan(dir.path()), 64, JoinMode::DrainLeftFirst, T).expect("deadlock");
    assert_eq!(seen, Seen { left: n, right: n });
    // the spill file has no name: nothing is left in the directory
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

fn super_lines() -> usize {
    CHUNK / LINE
}

#[test]
fn lockstep_through_spill_edges() {
    let dir = tempfile::tempdir().unwrap();
    let e = spill_plan(dir.path()).with_spill_mem(64 << 10);
    let seen = run(&e, 32, JoinMode::Lockstep, T).expect("deadlock");
    assert_eq!(seen.left, 32 * super_lines());
}

#[test]
fn select_through_spill_edges() {
    let dir = tempfile::tempdir().unwrap();
    let e = spill_plan(dir.path()).with_spill_mem(64 << 10);
    let seen = run(&e, 32, JoinMode::Select, T).expect("deadlock");
    assert_eq!(
        seen,
        Seen {
            left: 32 * super_lines(),
            right: 32 * super_lines()
        }
    );
}
