//! UI와 무관한 카운트다운 상태머신. 시간은 틱 횟수가 아니라 `Instant` 기준으로 계산한다.

use std::time::{Duration, Instant};

/// 화면 표시가 `MM:SS` 두 자리씩이므로 99:59가 상한.
pub const MAX_SECONDS: u32 = 99 * 60 + 59;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// 초기 상태: 설정값이 보이고 [시작]
    Idle,
    /// 진행 중: [중지]
    Running,
    /// 중지됨: [재개] [초기화]
    Paused,
    /// 0 도달: 알림 중, [반복] [초기화]
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Resume,
    Reset,
    Repeat,
}

/// 휠 조정이 무엇을 바꿨는지. `Preset`이면 설정 파일에도 저장해야 한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjusted {
    Preset,
    Remaining,
}

#[derive(Clone, Debug)]
pub struct Countdown {
    preset: u32,
    phase: Phase,
    /// Running이 아닐 때의 남은 시간
    remaining: Duration,
    /// Running일 때의 종료 시각
    deadline: Option<Instant>,
}

impl Countdown {
    pub fn new(preset_secs: u32) -> Self {
        let preset = preset_secs.min(MAX_SECONDS);
        Self { preset, phase: Phase::Idle, remaining: secs(preset), deadline: None }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn preset(&self) -> u32 {
        self.preset
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        match (self.phase, self.deadline) {
            (Phase::Running, Some(deadline)) => deadline.saturating_duration_since(now),
            _ => self.remaining,
        }
    }

    /// 표시용 초. 올림이라서 시작 직후 30:00이 보이고, 정확히 0이 될 때 00:00이 된다.
    pub fn display_secs(&self, now: Instant) -> u32 {
        let r = self.remaining(now);
        let whole = r.as_secs() + u64::from(r.subsec_nanos() > 0);
        whole.min(u64::from(MAX_SECONDS)) as u32
    }

    /// 진행 중일 때, 화면의 초(올림)가 다음에 바뀔 때까지 남은 시간. 마지막 1초에서는 끝나는 순간까지.
    /// 진행 중이 아니면 저절로 바뀔 일이 없으므로 None.
    pub fn until_next_change(&self, now: Instant) -> Option<Duration> {
        if self.phase != Phase::Running {
            return None;
        }
        let shown = self.display_secs(now);
        Some(self.remaining(now).saturating_sub(secs(shown.saturating_sub(1))))
    }

    /// 시작/재개/반복 버튼을 누를 수 있는지 (0초짜리 타이머는 돌릴 수 없다).
    pub fn can_run(&self, now: Instant) -> bool {
        match self.phase {
            Phase::Idle | Phase::Finished => self.preset > 0,
            Phase::Paused => self.display_secs(now) > 0,
            Phase::Running => false,
        }
    }

    /// 버튼 동작. 현재 상태에서 허용되지 않는 동작이면 아무것도 하지 않고 false.
    pub fn apply(&mut self, action: Action, now: Instant) -> bool {
        match (self.phase, action) {
            (Phase::Idle, Action::Start) | (Phase::Finished, Action::Repeat) if self.preset > 0 => {
                self.run_for(secs(self.preset), now);
            }
            (Phase::Paused, Action::Resume) if !self.remaining.is_zero() => {
                self.run_for(self.remaining, now);
            }
            // 끝날 시각이 이미 지났으면 멈추지 않는다: 남은 시간 0으로 멈춘 상태(재개도 못 하는)가 생기지 않게.
            // 그런 카드는 `tick`으로 끝남이 되어야 한다.
            (Phase::Running, Action::Stop) if !self.remaining(now).is_zero() => {
                self.remaining = self.remaining(now);
                self.deadline = None;
                self.phase = Phase::Paused;
            }
            (Phase::Paused | Phase::Finished, Action::Reset) => {
                self.remaining = secs(self.preset);
                self.deadline = None;
                self.phase = Phase::Idle;
            }
            _ => return false,
        }
        true
    }

    /// 휠 조정 (총 초에 `delta`를 더함, 0..=MAX로 고정).
    /// - Idle: 설정값 자체가 바뀐다 → 저장 대상
    /// - Paused: 남은 시간만 바뀐다 (초기화하면 설정값으로 돌아감)
    /// - Running/Finished: 수정 불가
    pub fn adjust(&mut self, delta: i32, now: Instant) -> Option<Adjusted> {
        match self.phase {
            Phase::Idle => {
                self.preset = clamp_add(self.preset, delta);
                self.remaining = secs(self.preset);
                Some(Adjusted::Preset)
            }
            Phase::Paused => {
                let shown = self.display_secs(now);
                self.remaining = secs(clamp_add(shown, delta));
                Some(Adjusted::Remaining)
            }
            Phase::Running | Phase::Finished => None,
        }
    }

    /// 시간이 다 된 것처럼 바로 완료(알림) 상태로. 이미 돌아가는 중이거나 이미 완료면 그대로 두고 false.
    /// (VIP 자동 알림: 룬을 풀었을 때 VIP 부스터 칸에 사용)
    pub fn alert_now(&mut self) -> bool {
        match self.phase {
            Phase::Idle | Phase::Paused => {
                self.phase = Phase::Finished;
                self.remaining = Duration::ZERO;
                self.deadline = None;
                true
            }
            Phase::Running | Phase::Finished => false,
        }
    }

    /// 주기적으로 호출. 이번 호출에서 완료 상태로 바뀌었으면 true.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.phase == Phase::Running && self.remaining(now).is_zero() {
            self.phase = Phase::Finished;
            self.remaining = Duration::ZERO;
            self.deadline = None;
            return true;
        }
        false
    }

    fn run_for(&mut self, duration: Duration, now: Instant) {
        self.deadline = Some(now + duration);
        self.phase = Phase::Running;
    }
}

/// 총 초 → (분, 초). 초는 항상 0..=59.
pub fn split_mm_ss(total: u32) -> (u32, u32) {
    (total / 60, total % 60)
}

fn secs(s: u32) -> Duration {
    Duration::from_secs(u64::from(s))
}

fn clamp_add(value: u32, delta: i32) -> u32 {
    (i64::from(value) + i64::from(delta)).clamp(0, i64::from(MAX_SECONDS)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn starts_idle_and_shows_preset() {
        let now = t0();
        let c = Countdown::new(1800);
        assert_eq!(c.phase(), Phase::Idle);
        assert_eq!(c.display_secs(now), 1800);
    }

    #[test]
    fn stop_after_the_end_is_refused_so_the_card_finishes() {
        let now = t0();
        let mut c = Countdown::new(10);
        c.apply(Action::Start, now);
        // 끝날 시각이 지났지만 아직 tick 전: 멈추면 남은 0초로 멈춘 상태가 되므로 거절
        let late = now + Duration::from_secs(10);
        assert!(!c.apply(Action::Stop, late));
        assert_eq!(c.phase(), Phase::Running);
        assert!(c.tick(late));
        assert_eq!(c.phase(), Phase::Finished);
        // 끝나기 직전에는 평소대로 멈추고, 올림으로 1초가 보이며 재개할 수 있다
        let mut d = Countdown::new(10);
        d.apply(Action::Start, now);
        let just_before = late - Duration::from_millis(300);
        assert!(d.apply(Action::Stop, just_before));
        assert_eq!(d.display_secs(just_before), 1);
        assert!(d.can_run(just_before));
    }

    #[test]
    fn next_change_is_the_next_whole_second_or_the_end() {
        let now = t0();
        let ms = Duration::from_millis;
        let mut c = Countdown::new(3);
        assert_eq!(c.until_next_change(now), None, "idle");
        c.apply(Action::Start, now);
        // 3.0초 남음(표시 3) → 2.0초 남을 때 표시 2
        assert_eq!(c.until_next_change(now), Some(ms(1000)));
        // 1.7초 남음(표시 2) → 0.7초 뒤 표시 1
        assert_eq!(c.until_next_change(now + ms(1300)), Some(ms(700)));
        // 0.4초 남음(표시 1) → 끝나는 순간까지
        assert_eq!(c.until_next_change(now + ms(2600)), Some(ms(400)));
        c.apply(Action::Stop, now + ms(2600));
        assert_eq!(c.until_next_change(now + ms(2600)), None, "paused");
    }

    #[test]
    fn full_cycle_start_stop_resume_finish_repeat_reset() {
        let now = t0();
        let mut c = Countdown::new(10);
        assert!(c.apply(Action::Start, now));
        assert_eq!(c.display_secs(now), 10);
        assert_eq!(c.display_secs(now + Duration::from_millis(300)), 10);

        let at = now + Duration::from_millis(3300);
        assert!(c.apply(Action::Stop, at));
        assert_eq!(c.phase(), Phase::Paused);
        // 정지 시점 표시는 올림 (6.7초 남음 → 7)
        assert_eq!(c.display_secs(at + Duration::from_secs(100)), 7);

        let resumed = at + Duration::from_secs(100);
        assert!(c.apply(Action::Resume, resumed));
        assert!(!c.tick(resumed + Duration::from_millis(6600)));
        assert!(c.tick(resumed + Duration::from_millis(6700)));
        assert_eq!(c.phase(), Phase::Finished);
        assert_eq!(c.display_secs(resumed), 0);

        let again = resumed + Duration::from_secs(50);
        assert!(c.apply(Action::Repeat, again));
        assert_eq!(c.phase(), Phase::Running);
        assert_eq!(c.display_secs(again), 10);

        assert!(c.apply(Action::Stop, again));
        assert!(c.apply(Action::Reset, again));
        assert_eq!(c.phase(), Phase::Idle);
        assert_eq!(c.display_secs(again), 10);
    }

    #[test]
    fn invalid_actions_are_ignored() {
        let now = t0();
        let mut c = Countdown::new(10);
        assert!(!c.apply(Action::Stop, now));
        assert!(!c.apply(Action::Resume, now));
        assert!(!c.apply(Action::Reset, now));
        assert!(!c.apply(Action::Repeat, now));
        c.apply(Action::Start, now);
        assert!(!c.apply(Action::Start, now));
        assert!(!c.apply(Action::Reset, now));
    }

    #[test]
    fn adjust_clamps_to_zero_and_max() {
        let now = t0();
        let mut c = Countdown::new(30);
        assert_eq!(c.adjust(-60, now), Some(Adjusted::Preset));
        assert_eq!(c.preset(), 0);
        assert_eq!(c.adjust(-1, now), Some(Adjusted::Preset));
        assert_eq!(c.preset(), 0);

        let mut c = Countdown::new(MAX_SECONDS - 10);
        c.adjust(60, now);
        assert_eq!(c.preset(), MAX_SECONDS);
    }

    #[test]
    fn adjust_carries_across_minute_boundary() {
        let now = t0();
        let mut c = Countdown::new(59);
        c.adjust(1, now);
        assert_eq!(split_mm_ss(c.display_secs(now)), (1, 0));
        c.adjust(-1, now);
        assert_eq!(split_mm_ss(c.display_secs(now)), (0, 59));
    }

    #[test]
    fn adjust_while_paused_changes_remaining_not_preset() {
        let now = t0();
        let mut c = Countdown::new(100);
        c.apply(Action::Start, now);
        let at = now + Duration::from_millis(10_400); // 89.6초 남음 → 90 표시
        c.apply(Action::Stop, at);
        assert_eq!(c.adjust(-5, at), Some(Adjusted::Remaining));
        assert_eq!(c.display_secs(at), 85);
        assert_eq!(c.preset(), 100);
        c.apply(Action::Reset, at);
        assert_eq!(c.display_secs(at), 100);
    }

    #[test]
    fn adjust_blocked_while_running_or_finished() {
        let now = t0();
        let mut c = Countdown::new(1);
        c.apply(Action::Start, now);
        assert_eq!(c.adjust(10, now), None);
        c.tick(now + Duration::from_secs(1));
        assert_eq!(c.phase(), Phase::Finished);
        assert_eq!(c.adjust(10, now), None);
    }

    #[test]
    fn zero_time_cannot_run() {
        let now = t0();
        let mut c = Countdown::new(0);
        assert!(!c.can_run(now));
        assert!(!c.apply(Action::Start, now));

        let mut c = Countdown::new(5);
        c.apply(Action::Start, now);
        c.apply(Action::Stop, now);
        c.adjust(-60, now);
        assert!(!c.can_run(now));
        assert!(!c.apply(Action::Resume, now));
    }

    #[test]
    fn split_keeps_seconds_below_sixty() {
        assert_eq!(split_mm_ss(0), (0, 0));
        assert_eq!(split_mm_ss(110), (1, 50));
        assert_eq!(split_mm_ss(1824), (30, 24));
        assert_eq!(split_mm_ss(MAX_SECONDS), (99, 59));
    }

    #[test]
    fn alert_now_only_from_idle_or_paused() {
        let now = t0();
        let mut idle = Countdown::new(110);
        assert!(idle.alert_now());
        assert_eq!(idle.phase(), Phase::Finished);
        assert!(!idle.alert_now(), "already finished: no change");
        // 완료 상태에서 [반복] → 설정값부터 다시
        assert!(idle.apply(Action::Repeat, now));
        assert_eq!(idle.display_secs(now), 110);

        let mut running = Countdown::new(110);
        running.apply(Action::Start, now);
        assert!(!running.alert_now());
        assert_eq!(running.phase(), Phase::Running);

        let mut paused = Countdown::new(110);
        paused.apply(Action::Start, now);
        paused.apply(Action::Stop, now + Duration::from_secs(5));
        assert!(paused.alert_now());
        assert_eq!(paused.phase(), Phase::Finished);
        assert!(paused.apply(Action::Reset, now));
        assert_eq!(paused.display_secs(now), 110);
    }
}
