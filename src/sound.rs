//! 사운드 전용 스레드 하나에서 모든 소리를 낸다 (ref/maple-alarm의 방식).
//! 스레드가 하나뿐이라 알림음은 타이머가 몇 개 끝났든 항상 한 줄기만 울린다.

use std::f32::consts::TAU;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Media::Audio::{PlaySoundA, SND_MEMORY, SND_SYNC, waveOutSetVolume};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 시작·재개·반복 (상승음)
    Rise,
    /// 중지·초기화 (하강음)
    Fall,
}

enum Cmd {
    Alarm(bool),
    Effect(Effect),
}

/// 알림음 한 번 울린 뒤 쉬는 간격
const ALARM_GAP: Duration = Duration::from_millis(400);

pub struct Sound {
    tx: Sender<Cmd>,
    alarming: bool,
}

impl Sound {
    pub fn spawn(volume: u8) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("sound".into())
            .spawn(move || run(rx, volume))
            .expect("failed to spawn sound thread");
        Self { tx, alarming: false }
    }

    pub fn effect(&self, effect: Effect) {
        let _ = self.tx.send(Cmd::Effect(effect));
    }

    /// 알림음 켜기/끄기. 상태가 바뀔 때만 스레드에 알린다.
    pub fn set_alarm(&mut self, on: bool) {
        if self.alarming != on {
            self.alarming = on;
            let _ = self.tx.send(Cmd::Alarm(on));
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
    let tones = Tones {
        alarm: make_wav(1200, 100),
        low: make_wav(1800, 80),
        high: make_wav(2400, 80),
    };

    // 흐름: [명령 기다림] → [효과음] → (알림 중이면) [삑 한 번] → 반복.
    // 알림 중에는 삑 사이 간격(ALARM_GAP)만큼만 기다리고, 그 사이 버튼이 눌리면 바로 효과음을 낸다.
    let mut alarming = false;
    let mut effect = None;
    loop {
        let first = if effect.is_some() {
            None // 바로 앞에서 받아 둔 효과음이 있으면 기다리지 않고 바로 낸다
        } else if alarming {
            match rx.recv_timeout(ALARM_GAP) {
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
        absorb(first.into_iter().chain(rx.try_iter()), &mut alarming, &mut effect);

        match effect.take() {
            Some(Effect::Rise) => {
                play(&tones.low);
                play(&tones.high);
            }
            Some(Effect::Fall) => {
                play(&tones.high);
                play(&tones.low);
            }
            None => {}
        }

        // 삑 직전에 한 번 더 확인: 효과음이 나는 동안 "알림 끄기"가 도착했을 수 있다.
        // (이 확인이 없으면 버튼음 뒤에 알림음이 한 번 더 울릴 수 있었다)
        absorb(rx.try_iter(), &mut alarming, &mut effect);
        if alarming && effect.is_none() {
            play(&tones.alarm);
        }
    }
}

fn absorb(cmds: impl Iterator<Item = Cmd>, alarming: &mut bool, effect: &mut Option<Effect>) {
    for cmd in cmds {
        match cmd {
            Cmd::Alarm(on) => *alarming = on,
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
