//! 실행 파일과 같은 폴더의 `config.toml`.
//! - 파일이 없으면 기본값으로 시작하고, 처음 저장할 때 만든다.
//! - 파일을 읽지 못하면(문법 오류 등) 기본값으로 시작하되, 사용자의 파일을 덮어쓰지 않는다.
//! - 예전 형식(새 항목이 없는 파일)도 그대로 읽고, 빠진 항목은 칸별 기본값으로 채운다.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::timer::MAX_SECONDS;

pub const TIMER_COUNT: usize = 4;
pub const FILE_NAME: &str = "config.toml";

/// 칸 번호 (화면 배치: 0 1 / 2 3)
pub const RUNE: usize = 1;
pub const VIP: usize = 3;

/// 최소 창 크기 (논리 px). ui/app.slint의 floor-width/floor-height와 같아야 한다.
pub const MIN_WINDOW: (f32, f32) = (180.0, 125.0);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 알림음/효과음 볼륨 (0~100)
    pub volume: u8,
    /// 룬 해제 타이머를 시작/반복하면 VIP 부스터 칸을 바로 알림 상태로
    pub vip_auto: bool,
    /// 마지막 창 크기 (논리 px). 없으면 기본 크기.
    pub window: Option<WindowSize>,
    /// 마지막 창 위치 (화면 물리 px, 창 왼쪽 위). 없으면 화면 오른쪽 아래.
    pub position: Option<WindowPos>,
    pub timers: Vec<TimerConfig>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPos {
    pub x: i32,
    pub y: i32,
}

impl WindowPos {
    /// 말이 안 되는 값은 버린다. 화면 밖인지는 켤 때 모니터 기준으로 다시 맞춘다.
    fn sanitized(self) -> Option<Self> {
        let ok = |v: i32| v.abs() < 100_000;
        (ok(self.x) && ok(self.y)).then_some(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerConfig {
    pub name: String,
    /// 총 초 (예: 30분 = 1800)
    pub seconds: u32,
    /// 끝났을 때 알림음 (false면 깜빡임만). 파일에 없으면 칸별 기본값.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<bool>,
}

impl TimerConfig {
    pub fn sound(&self) -> bool {
        self.sound.unwrap_or(true)
    }
}

impl Default for Config {
    fn default() -> Self {
        let timer = |name: &str, seconds, sound| TimerConfig { name: name.to_owned(), seconds, sound: Some(sound) };
        Self {
            volume: 60,
            vip_auto: false,
            window: None,
            position: None,
            timers: vec![
                timer("경험치 쿠폰", 30 * 60, true),
                // 룬은 15분 정각에 못 풀 때가 많아서 소리 없이 깜빡임만
                timer("룬 해제", 15 * 60, false),
                timer("야누스 재설치", 10 * 60, true),
                timer("VIP 부스터", 60 + 50, true),
            ],
        }
    }
}

impl Config {
    /// 값 범위를 맞추고 타이머가 정확히 4개가 되게 한다.
    fn normalized(mut self) -> Self {
        let defaults = Config::default().timers;
        self.timers.truncate(TIMER_COUNT);
        for d in defaults.iter().skip(self.timers.len()) {
            self.timers.push(d.clone());
        }
        for (t, d) in self.timers.iter_mut().zip(&defaults) {
            t.seconds = t.seconds.min(MAX_SECONDS);
            t.sound = t.sound.or(d.sound);
        }
        self.volume = self.volume.min(100);
        self.window = self.window.and_then(WindowSize::sanitized);
        self.position = self.position.and_then(WindowPos::sanitized);
        self
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str::<Config>(text).map(Config::normalized)
    }
}

impl WindowSize {
    /// 최소 크기 이상으로. 말이 안 되는 값(NaN, 음수, 비정상적으로 큰 값)은 버린다.
    fn sanitized(self) -> Option<Self> {
        let ok = |v: f32| v.is_finite() && v > 0.0 && v < 20_000.0;
        (ok(self.width) && ok(self.height)).then(|| Self {
            width: self.width.max(MIN_WINDOW.0).round(),
            height: self.height.max(MIN_WINDOW.1).round(),
        })
    }

    pub fn new(width: f32, height: f32) -> Option<Self> {
        Self { width, height }.sanitized()
    }
}

pub struct ConfigStore {
    path: PathBuf,
    pub config: Config,
    /// false면 저장하지 않는다 (읽기 실패한 파일 보호)
    writable: bool,
    /// 읽기 실패 시 사용자에게 보여줄 짧은 안내
    pub problem: Option<String>,
}

impl ConfigStore {
    pub fn load_beside_exe() -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::load(dir.join(FILE_NAME))
    }

    pub fn load(path: PathBuf) -> Self {
        match std::fs::read_to_string(&path) {
            Ok(text) => match Config::parse(&text) {
                Ok(config) => Self { path, config, writable: true, problem: None },
                Err(_) => Self {
                    path,
                    config: Config::default(),
                    writable: false,
                    problem: Some(format!("{FILE_NAME} 오류 · 기본값 사용")),
                },
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Self { path, config: Config::default(), writable: true, problem: None }
            }
            Err(_) => Self {
                path,
                config: Config::default(),
                writable: false,
                problem: Some(format!("{FILE_NAME} 읽기 실패 · 기본값 사용")),
            },
        }
    }

    /// 임시 파일에 쓴 뒤 교체해서, 도중에 꺼져도 파일이 깨지지 않게 한다.
    pub fn save(&self) -> std::io::Result<()> {
        if !self.writable {
            return Ok(());
        }
        let text = toml::to_string_pretty(&self.config).map_err(std::io::Error::other)?;
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mca-test-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE_NAME)
    }

    #[test]
    fn defaults_match_spec() {
        let c = Config::default();
        let secs: Vec<u32> = c.timers.iter().map(|t| t.seconds).collect();
        assert_eq!(secs, vec![1800, 900, 600, 110]);
        let sounds: Vec<bool> = c.timers.iter().map(TimerConfig::sound).collect();
        assert_eq!(sounds, vec![true, false, true, true]);
        assert!(!c.vip_auto);
        assert_eq!(c.window, None);
    }

    #[test]
    fn partial_file_is_filled_and_clamped() {
        let c = Config::parse("volume = 250\n[[timers]]\nname = \"a\"\nseconds = 999999\n").unwrap();
        assert_eq!(c.volume, 100);
        assert_eq!(c.timers.len(), TIMER_COUNT);
        assert_eq!(c.timers[0].seconds, MAX_SECONDS);
        assert_eq!(c.timers[1], Config::default().timers[1]);
    }

    /// 새 항목(sound, vip_auto, window)이 없는 예전 파일: 룬은 여전히 소리 없음이어야 한다.
    #[test]
    fn old_format_file_gets_per_slot_defaults() {
        let old = r#"
volume = 40

[[timers]]
name = "경험치 쿠폰"
seconds = 1800

[[timers]]
name = "룬 해제"
seconds = 930

[[timers]]
name = "야누스 재설치"
seconds = 600

[[timers]]
name = "VIP 부스터"
seconds = 110
"#;
        let c = Config::parse(old).unwrap();
        assert_eq!(c.volume, 40);
        assert_eq!(c.timers[RUNE].seconds, 930);
        assert!(!c.timers[RUNE].sound());
        assert!(c.timers[VIP].sound());
        assert!(!c.vip_auto);
        assert_eq!(c.window, None);
    }

    #[test]
    fn explicit_sound_setting_wins_over_default() {
        let text = "[[timers]]\nname=\"a\"\nseconds=1\nsound=false\n[[timers]]\nname=\"b\"\nseconds=1\nsound=true\n";
        let c = Config::parse(text).unwrap();
        assert!(!c.timers[0].sound());
        assert!(c.timers[RUNE].sound());
    }

    #[test]
    fn window_size_is_clamped_and_garbage_dropped() {
        let c = Config::parse("[window]\nwidth = 10\nheight = 300.4\n").unwrap();
        assert_eq!(c.window, Some(WindowSize { width: MIN_WINDOW.0, height: 300.0 }));
        let c = Config::parse("[window]\nwidth = -5\nheight = 300\n").unwrap();
        assert_eq!(c.window, None);
    }

    #[test]
    fn window_position_reads_negative_and_drops_garbage() {
        // 왼쪽/위쪽에 있는 보조 모니터는 좌표가 음수다
        let c = Config::parse("[position]\nx = -1500\ny = 20\n").unwrap();
        assert_eq!(c.position, Some(WindowPos { x: -1500, y: 20 }));
        let c = Config::parse("[position]\nx = 99999999\ny = 0\n").unwrap();
        assert_eq!(c.position, None);
        assert_eq!(Config::default().position, None);
    }

    #[test]
    fn missing_file_uses_defaults_and_save_creates_it() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        let mut store = ConfigStore::load(path.clone());
        assert!(store.problem.is_none());
        assert_eq!(store.config, Config::default());
        assert!(!path.exists(), "loading must not create the file");

        store.config.timers[3].seconds = 120;
        store.config.vip_auto = true;
        store.config.window = WindowSize::new(300.0, 200.0);
        store.config.position = Some(WindowPos { x: -40, y: 900 });
        store.save().unwrap();
        let reloaded = ConfigStore::load(path.clone());
        assert_eq!(reloaded.config, store.config);
        let _ = std::fs::remove_file(&path);
    }

    /// 크기를 한 번도 안 바꾼 상태(window = None)로 저장해도 실패하지 않아야 한다.
    #[test]
    fn default_config_round_trips() {
        let path = temp_path("default-roundtrip");
        let _ = std::fs::remove_file(&path);
        let store = ConfigStore::load(path.clone());
        store.save().unwrap();
        assert_eq!(ConfigStore::load(path.clone()).config, Config::default());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn broken_file_is_never_overwritten() {
        let path = temp_path("broken");
        let broken = "this is = = not toml [[[";
        std::fs::write(&path, broken).unwrap();
        let mut store = ConfigStore::load(path.clone());
        assert!(store.problem.is_some());
        store.config.timers[0].seconds = 5;
        store.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        let _ = std::fs::remove_file(&path);
    }
}
