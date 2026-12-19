use super::*;

#[test]
fn rapid_tab_changes_start_from_the_visible_position() {
    let start = Instant::now();
    let duration = Duration::from_millis(400);
    let mut motion = Transition::new([3.0, 70.0]);
    motion.retarget([75.0, 70.0], start, duration, EASE_SPRING);
    let now = start + Duration::from_millis(130);
    let (visible, running) = motion.sample(now, duration, EASE_SPRING);
    assert!(running);
    motion.retarget([39.0, 83.0], now, duration, EASE_SPRING);
    let (restarted, _) = motion.sample(now, duration, EASE_SPRING);
    assert_eq!(visible, restarted);
    assert_eq!(
        motion.sample(now + duration, duration, EASE_SPRING),
        ([39.0, 83.0], false)
    );
}

#[test]
fn mix_color_oklch_returns_exact_endpoints_and_midpoint() {
    let a = Color::new(0x34425f);
    let b = Color::new(0x8bd47e);
    assert_eq!(mix_color_oklch(a, b, 0.0), a);
    assert_eq!(mix_color_oklch(a, b, 1.0), b);
    let mid = mix_color_oklch(a, b, 0.5);
    assert_ne!(mid, a);
    assert_ne!(mid, b);
}

#[test]
fn presence_state_transitions_and_settles() {
    let timing = (
        PresenceTiming::new(200, EASE_SETTLE),
        PresenceTiming::new(150, EASE_OUT),
    );
    let t0 = Instant::now();
    let mut state = PresenceState::new(false);
    assert!(!state.is_mounted());
    state.sample_open(true, t0, timing, false);
    assert!(state.is_mounted());
    let (f_mid, running) = state.sample_open(true, t0 + Duration::from_millis(100), timing, false);
    assert!(running && f_mid > 0.0 && f_mid < 1.0);
    let (f_end, running_end) = state.sample_open(true, t0 + timing.0.duration, timing, false);
    assert!(!running_end && (f_end - 1.0).abs() < 1e-6);

    let t1 = t0 + Duration::from_millis(300);
    state.sample_open(false, t1, timing, false);
    assert!(state.is_mounted());
    let (f_out, running_out) = state.sample_open(false, t1 + timing.1.duration, timing, false);
    assert!(!running_out && f_out == 0.0);
    assert!(!state.is_mounted());
}
#[test]
fn interrupted_presence_resumes_from_the_current_opacity() {
    let start = Instant::now();
    let timing = (
        PresenceTiming::new(180, EASE_SETTLE).delay(100),
        PresenceTiming::new(80, EASE_OUT),
    );
    let mut state = PresenceState::new(false);
    state.sample_open(true, start, timing, false);
    assert_eq!(
        state.sample_open(true, start + Duration::from_millis(90), timing, false),
        (0.0, true)
    );
    let closing = start + Duration::from_millis(140);
    let visible = state.sample_open(true, closing, timing, false).0;
    assert_eq!(state.sample_open(false, closing, timing, false).0, visible);
    let reopening = closing + Duration::from_millis(8);
    let visible = state.sample_open(false, reopening, timing, false).0;
    assert_eq!(state.sample_open(true, reopening, timing, false).0, visible);
}
