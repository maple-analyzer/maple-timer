//! 타이머 6개와 켜짐 상태. UI·소리와 무관하다.
//!
//! - 명령(버튼, 휠, VIP 자동 알림)은 켜진 카드에만 간다. 꺼진 카드는 `get_mut`이 None을 돌려준다.
//! - 카드는 처음 상태(Idle: 설정 시간 + [시작])일 때만 끌 수 있고, 마지막 하나는 끌 수 없다.
//!   그래서 꺼진 카드는 항상 Idle이다. 안 보이는 카드가 돌거나 알림을 내는 일이 없다.

use std::time::Instant;

use crate::config::{Slot, TIMER_COUNT};
use crate::timer::{Action, Adjusted, Countdown, Phase};

pub struct Cards {
    timers: Vec<Countdown>,
    enabled: [bool; TIMER_COUNT],
}

/// 버튼을 눌러 상태가 바뀌었을 때의 결과
pub struct Pressed {
    /// VIP 자동 알림으로 VIP 부스터 카드가 알림 상태가 되었는지
    pub vip_alerted: bool,
}

impl Cards {
    pub fn new(presets: [u32; TIMER_COUNT], enabled: [bool; TIMER_COUNT]) -> Self {
        Self { timers: presets.into_iter().map(Countdown::new).collect(), enabled }
    }

    pub fn timer(&self, i: usize) -> &Countdown {
        &self.timers[i]
    }

    pub fn timers(&self) -> &[Countdown] {
        &self.timers
    }

    pub fn enabled(&self) -> [bool; TIMER_COUNT] {
        self.enabled
    }

    /// 켜진 카드만 꺼낼 수 있다. 모든 명령은 이 함수를 거친다.
    fn get_mut(&mut self, i: usize) -> Option<&mut Countdown> {
        if *self.enabled.get(i)? { self.timers.get_mut(i) } else { None }
    }

    /// 지금 켜고 끌 수 있는지 (트레이 메뉴 항목을 누를 수 있는지). 없는 번호면 false.
    pub fn can_toggle(&self, i: usize) -> bool {
        let Some(&on) = self.enabled.get(i) else { return false };
        if !on {
            return true;
        }
        let on_count = self.enabled.iter().filter(|&&e| e).count();
        self.timers[i].phase() == Phase::Idle && on_count > 1
    }

    /// 켜고 끄기. 지금 바꿀 수 없으면 그대로 두고 false.
    pub fn toggle(&mut self, i: usize) -> bool {
        if !self.can_toggle(i) {
            return false;
        }
        self.enabled[i] = !self.enabled[i];
        true
    }

    /// 버튼. 꺼진 카드이거나 지금 상태에서 안 되는 동작이면 None.
    /// `vip_auto`: 룬을 새로 풀었을 때(시작/반복) VIP 부스터 카드를 알림 상태로.
    /// 재개는 새로 푼 게 아니라서 제외하고, VIP 카드가 꺼져 있으면 명령이 가지 않는다.
    pub fn press(&mut self, i: usize, action: Action, vip_auto: bool, now: Instant) -> Option<Pressed> {
        if !self.get_mut(i)?.apply(action, now) {
            return None;
        }
        let rune_released = i == Slot::Rune.index() && matches!(action, Action::Start | Action::Repeat);
        let vip_alerted =
            rune_released && vip_auto && self.get_mut(Slot::Vip.index()).is_some_and(Countdown::alert_now);
        Some(Pressed { vip_alerted })
    }

    /// 휠 조정. 꺼진 카드이거나 지금 바꿀 수 없으면 None.
    pub fn adjust(&mut self, i: usize, delta: i32, now: Instant) -> Option<Adjusted> {
        self.get_mut(i)?.adjust(delta, now)
    }

    /// "모두 초기화"로 바뀔 카드가 있는지 (트레이 메뉴 항목을 누를 수 있는지). 꺼진 카드는 늘 Idle이다.
    pub fn can_reset_all(&self) -> bool {
        self.timers.iter().any(|t| t.phase() != Phase::Idle)
    }

    /// 모두 초기화: 돌고 있는 카드는 멈추고, 처음 상태가 아닌 카드를 전부 처음 상태로. 바뀐 카드가 있으면 true.
    pub fn reset_all(&mut self, now: Instant) -> bool {
        let mut any = false;
        for i in 0..TIMER_COUNT {
            let Some(t) = self.get_mut(i) else { continue };
            // 끝날 시각이 지난 카드는 멈출 수 없으니(`Countdown::apply`) 먼저 끝남으로 정리한다
            t.tick(now);
            t.apply(Action::Stop, now);
            any |= t.apply(Action::Reset, now);
        }
        any
    }

    /// 주기적으로 호출. 이번에 끝난 카드가 있으면 true. (꺼진 카드는 Idle이라 끝날 일이 없다)
    pub fn tick(&mut self, now: Instant) -> bool {
        self.timers.iter_mut().fold(false, |any, t| t.tick(now) | any)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNE: usize = Slot::Rune.index();
    const VIP: usize = Slot::Vip.index();
    const EXP: usize = Slot::Exp.index();

    fn cards(enabled: [bool; TIMER_COUNT]) -> Cards {
        Cards::new([1800, 1200, 900, 600, 55, 110], enabled)
    }

    #[test]
    fn only_idle_cards_and_never_the_last_one_can_be_turned_off() {
        let now = Instant::now();
        let mut c = cards([true, false, true, true, false, true]);
        c.press(EXP, Action::Start, false, now).unwrap();
        assert!(!c.toggle(EXP), "running");
        c.press(EXP, Action::Stop, false, now).unwrap();
        assert!(!c.toggle(EXP), "paused");
        c.press(EXP, Action::Reset, false, now).unwrap();
        assert!(c.toggle(EXP), "idle again");
        // 꺼진 카드는 언제든 켤 수 있다
        assert!(c.toggle(Slot::Fountain.index()));

        let mut last = cards([false, false, false, false, false, true]);
        assert!(!last.can_toggle(VIP));
        assert!(!last.toggle(VIP));
    }

    #[test]
    fn hidden_cards_get_no_commands() {
        let now = Instant::now();
        let union = Slot::Union.index();
        let mut c = cards([true, false, true, true, false, true]);
        assert!(c.press(union, Action::Start, false, now).is_none());
        assert!(c.adjust(union, 60, now).is_none());
        assert_eq!(c.timer(union).phase(), Phase::Idle);
        assert_eq!(c.timer(union).preset(), 1200);
    }

    #[test]
    fn reset_all_stops_and_resets_every_card() {
        let now = Instant::now();
        let mut c = cards([true, false, true, true, false, true]);
        assert!(!c.can_reset_all());
        c.press(EXP, Action::Start, false, now).unwrap();
        c.press(RUNE, Action::Start, false, now).unwrap();
        c.press(RUNE, Action::Stop, false, now).unwrap();
        c.adjust(RUNE, -60, now).unwrap();
        c.press(VIP, Action::Start, false, now).unwrap();
        c.tick(now + std::time::Duration::from_secs(110));
        assert!(c.can_reset_all());

        assert!(c.reset_all(now));
        assert!(c.timers().iter().all(|t| t.phase() == Phase::Idle));
        assert_eq!(c.timer(RUNE).display_secs(now), 900);
        assert!(!c.reset_all(now));
    }

    #[test]
    fn reset_all_also_resets_a_card_that_ended_before_the_tick() {
        let now = Instant::now();
        let mut c = cards([true; TIMER_COUNT]);
        c.press(VIP, Action::Start, false, now).unwrap();
        assert!(c.reset_all(now + std::time::Duration::from_secs(200)));
        assert_eq!(c.timer(VIP).phase(), Phase::Idle);
    }

    #[test]
    fn vip_auto_reaches_vip_only_when_it_is_on() {
        let now = Instant::now();
        let mut c = cards([true, false, true, true, false, false]);
        let pressed = c.press(RUNE, Action::Start, true, now).unwrap();
        assert!(!pressed.vip_alerted);
        assert_eq!(c.timer(VIP).phase(), Phase::Idle);

        let mut c = cards([true, false, true, true, false, true]);
        assert!(c.press(RUNE, Action::Start, true, now).unwrap().vip_alerted);
        assert_eq!(c.timer(VIP).phase(), Phase::Finished);
    }
}
