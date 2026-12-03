//! 사운드 전용 스레드 하나에서 모든 소리를 낸다 (ref/maple-alarm의 방식).
//! 스레드가 하나뿐이라 알림음은 타이머가 몇 개 끝났든 항상 한 줄기만 울린다.
//! 알림음은 기준 시각(깜빡임이 시작된 시각)에서 ALARM_PERIOD마다 울려서, 깜빡임과 박자가 맞는다.
//! 버튼 효과음이 끼어들어도 박자는 그대로이고, 효과음과 겹친 삑만 건너뛴다.

use std::f32::consts::TAU;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Media::Audio::{PlaySoundA, SND_MEMORY, SND_SYNC, waveOutSetVolume};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 시작·재개·반복 (상승음)
    Rise,
    /// 중지·초기화 (하강음)
    Fall,
}

enum Cmd {
    /// 알림음 기준 시각 (None이면 끔)
    Alarm(Option<Instant>),
    Effect(Effect),
}

/// 알림음 박자: 기준 시각부터 이 간격마다 삑 (100ms 울림 + 400ms 쉼). 깜빡임이 바뀌는 간격과 같다.
const ALARM_PERIOD: Duration = Duration::from_millis(500);

pub struct Sound {
    tx: Sender<Cmd>,
    alarm: Option<Instant>,
}

impl Sound {
    pub fn spawn(volume: u8) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("sound".into())
            .spawn(move || run(rx, volume))
            .expect("failed to spawn sound thread");
        Self { tx, alarm: None }
    }

    pub fn effect(&self, effect: Effect) {
        let _ = self.tx.send(Cmd::Effect(effect));
    }

    /// 알림음 켜기(`Some(기준 시각)`)/끄기(`None`). 바뀔 때만 스레드에 알린다.
    /// 기준 시각에 첫 삑, 그 뒤 ALARM_PERIOD마다 삑. 새 타이머가 끝나 기준이 바뀌면 그 순간부터 다시 센다.
    pub fn set_alarm(&mut self, since: Option<Instant>) {
        if self.alarm != since {
            self.alarm = since;
            let _ = self.tx.send(Cmd::Alarm(since));
        }
    }
}

struct Tones {
    alarm: Vec<u8>,
    low: Vec<u8>,
    high: Vec<u8>,
}

fn run(rx: Receiver<Cmd>, volume: u8) {
    set_process_volume(volume);
    let tones = Tones { alarm: make_wav(1200, 100), low: make_wav(1800, 80), high: make_wav(2400, 80) };

    // 흐름: [명령 또는 다음 삑 시각까지 기다림] → [효과음이 왔으면 바로 냄] → [삑 시각이 됐으면 삑] → 반복.
    // 삑 시각은 기준 시각에 묶여 있어서, 효과음이 끼어들어도 다음 삑은 원래 박자에 맞춰 울린다.
    let mut alarm: Option<Instant> = None;
    // 이번 기준 시각에서 마지막으로 울린 삑의 번호 (같은 삑을 두 번 울리지 않게)
    let mut beeped: Option<u32> = None;
    let mut effect = None;
    loop {
        let next_beep = alarm.map(|since| next_beat(since, beeped, Instant::now()));
        let first = if effect.is_some() {
            None // 바로 앞에서 받아 둔 효과음이 있으면 기다리지 않고 바로 낸다
        } else if let Some((_, at)) = next_beep {
            match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        };
        // 쌓인 명령은 한꺼번에 처리하고, 효과음은 마지막 하나만 낸다 (연타해도 밀리지 않게).
        absorb(first.into_iter().chain(rx.try_iter()), &mut alarm, &mut beeped, &mut effect);

        match effect.take() {
            Some(Effect::Rise) => {
                play(&tones.low);
                play(&tones.high);
                // 효과음이 나는 동안 지나간 삑은 건너뛴다 (밀려서 울리면 박자가 어긋난다)
                skip_passed(alarm, &mut beeped);
                continue;
            }
            Some(Effect::Fall) => {
                play(&tones.high);
                play(&tones.low);
                skip_passed(alarm, &mut beeped);
                continue;
            }
            None => {}
        }

        // 삑 시각이 됐는지 다시 계산한다 (명령이 와서 깼을 수도, 기준 시각이 바뀌었을 수도 있다).
        let Some(since) = alarm else { continue };
        let (n, at) = next_beat(since, beeped, Instant::now());
        if at <= Instant::now() {
            beeped = Some(n);
            play(&tones.alarm);
        }
    }
}

/// 기준 시각 `since`에서 아직 안 울린 다음 삑: (번호, 시각). 이미 지나간 삑은 건너뛴다.
fn next_beat(since: Instant, beeped: Option<u32>, now: Instant) -> (u32, Instant) {
    let period = ALARM_PERIOD.as_nanos();
    let elapsed = now.saturating_duration_since(since).as_nanos();
    // 지금 시각에 걸친 삑(정확히 지금이거나 막 지난 것)부터 본다: 늦게 깨어나도 그 삑은 울린다.
    let due = u32::try_from(elapsed / period).unwrap_or(u32::MAX);
    let n = match beeped {
        Some(last) if last >= due => last + 1,
        _ => due,
    };
    (n, since + ALARM_PERIOD * n)
}

/// 지금까지 시각이 된 삑은 울린 것으로 친다.
fn skip_passed(alarm: Option<Instant>, beeped: &mut Option<u32>) {
    if let Some(since) = alarm {
        let (n, at) = next_beat(since, *beeped, Instant::now());
        if at <= Instant::now() {
            *beeped = Some(n);
        }
    }
}

fn absorb(
    cmds: impl Iterator<Item = Cmd>,
    alarm: &mut Option<Instant>,
    beeped: &mut Option<u32>,
    effect: &mut Option<Effect>,
) {
    for cmd in cmds {
        match cmd {
            Cmd::Alarm(since) => {
                if *alarm != since {
                    *alarm = since;
                    *beeped = None;
                }
            }
            Cmd::Effect(e) => *effect = Some(e),
        }
    }
}

fn play(wav: &[u8]) {
    // SND_SYNC: 다 울릴 때까지 이 스레드만 기다린다 (UI는 영향 없음).
    unsafe {
        PlaySoundA(wav.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_SYNC);
    }
}

/// 이 프로그램의 소리 크기만 바꾼다 (시스템 전체 볼륨은 건드리지 않음).
fn set_process_volume(volume: u8) {
    let level = u32::from(volume.min(100)) * 0xFFFF / 100;
    unsafe {
        waveOutSetVolume(std::ptr::null_mut(), (level << 16) | level);
    }
}

/// 사인파 PCM WAV (44.1kHz, mono, 16-bit). 끝을 짧게 페이드해서 '딱' 소리를 줄인다.
fn make_wav(freq: u32, duration_ms: u32) -> Vec<u8> {
    const RATE: u32 = 44_100;
    const FADE: usize = 220; // 약 5ms
    let n = (RATE * duration_ms / 1000) as usize;
    let data_size = (n * 2) as u32;

    let mut buf = Vec::with_capacity(44 + n * 2);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_size).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&RATE.to_le_bytes());
    buf.extend_from_slice(&(RATE * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_size.to_le_bytes());

    for i in 0..n {
        let edge = i.min(n - 1 - i);
        let gain = if edge < FADE { edge as f32 / FADE as f32 } else { 1.0 };
        let t = i as f32 / RATE as f32;
        let sample = (f32::sin(TAU * freq as f32 * t) * 16_000.0 * gain) as i16;
        buf.extend_from_slice(&sample.to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_stay_on_the_grid_and_passed_ones_are_skipped() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_beat(t, None, t), (0, t), "first beep right at the start");
        assert_eq!(next_beat(t, Some(0), t + ms(100)), (1, t + ms(500)));
        assert_eq!(next_beat(t, Some(0), t + ms(499)), (1, t + ms(500)), "woke early: same beat");
        assert_eq!(next_beat(t, Some(0), t + ms(520)), (1, t + ms(500)), "woke late: still due");
        // 효과음 때문에 1.6초까지 막혔으면 그 사이 삑은 건너뛰고 지금 걸친 삑(3번)부터
        assert_eq!(next_beat(t, Some(0), t + ms(1600)), (3, t + ms(1500)));
    }
}
