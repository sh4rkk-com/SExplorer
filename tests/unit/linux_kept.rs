use super::Kept;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[test]
fn the_first_answer_is_waited_for_and_kept() {
    static LOOKS: AtomicU32 = AtomicU32::new(0);
    static ANSWER: Kept<u32> =
        Kept::new(Duration::from_secs(60), || LOOKS.fetch_add(1, SeqCst) + 1);
    assert_eq!(ANSWER.peek(|value| *value), None);
    for _ in 0..3 {
        assert_eq!(ANSWER.get(|| {}), 1);
    }
    ANSWER.expire();
    assert_eq!(ANSWER.peek(|value| *value), Some(1));
    assert_eq!(ANSWER.get(|| {}), 2);
}

#[test]
fn an_old_answer_is_given_at_once_while_a_new_one_is_found() {
    static LOOKS: AtomicU32 = AtomicU32::new(0);
    static TOLD: AtomicU32 = AtomicU32::new(0);
    static ANSWER: Kept<u32> = Kept::new(Duration::ZERO, || {
        let look = LOOKS.fetch_add(1, SeqCst);
        if look > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        look
    });
    assert_eq!(ANSWER.get(|| {}), 0);
    let begun = Instant::now();
    let tell = || {
        TOLD.fetch_add(1, SeqCst);
    };
    assert_eq!(ANSWER.get(tell), 0);
    assert_eq!(ANSWER.get(tell), 0);
    assert!(begun.elapsed() < Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!((TOLD.load(SeqCst), LOOKS.load(SeqCst)), (1, 2));
    assert_eq!(ANSWER.peek(|value| *value), Some(1));
}

#[test]
fn a_drive_that_never_answers_does_not_hold_up_the_window() {
    static ANSWER: Kept<u32> = Kept::new(Duration::ZERO, || {
        std::thread::sleep(Duration::from_secs(5));
        7
    });
    let begun = Instant::now();
    for _ in 0..50 {
        assert_eq!(ANSWER.get(|| {}), 0);
    }
    assert!(begun.elapsed() < Duration::from_secs(2));
}
