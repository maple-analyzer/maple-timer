//! 실행 파일과 같은 폴더의 `config.toml`.
//! - 파일이 없으면 기본값으로 시작하고, 처음 저장할 때 만든다.
//! - 파일을 읽지 못하면(문법 오류 등) 기본값으로 시작하되, 사용자의 파일을 덮어쓰지 않는다.
//! - 예전 형식(새 항목이 없는 파일)도 그대로 읽고, 빠진 항목은 칸별 기본값으로 채운다.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::layout::{Anchor, CELLS, CardSize, Corner, Grid};
use crate::timer::MAX_SECONDS;

pub const TIMER_COUNT: usize = CELLS;
pub const FILE_NAME: &str = "config.toml";

/// 칸 번호 = config.toml의 [[timers]] 순서 = 화면 순서 (왼쪽 위부터 3개씩 두 줄)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Exp,
    /// 유니온의 부·유니온의 행운 (보통 20분)
    Union,
    Rune,
    #[allow(dead_code, reason = "코드에서 따로 쓰지 않지만 번호 순서를 위해 자리를 지킨다")]
    Janus,
    Fountain,
    Vip,
}

impl Slot {
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 알림음/효과음 볼륨 (0~100)
    pub volume: u8,
    /// 룬 해제 타이머를 시작/반복하면 VIP 부스터 칸을 바로 알림 상태로
    pub vip_auto: bool,
    /// 카드 한 장 크기 (논리 px). 없으면 최소 크기.
    pub card: Option<CardSize>,
    /// 창의 고정 꼭짓점 (화면 물리 px). 없으면 화면 오른쪽 아래.
    pub anchor: Option<Anchor>,
    /// 예전 형식의 창 크기(2×2 창 전체, 논리 px)와 창 왼쪽 위 위치. 읽기만 하고 `card`·`anchor`로 옮긴다.
    #[serde(skip_serializing)]
    window: Option<LegacySize>,
    #[serde(skip_serializing)]
    position: Option<LegacyPos>,
    pub timers: Vec<TimerConfig>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct LegacySize {
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct LegacyPos {
    x: i32,
    y: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerConfig {
    pub name: String,
    /// 총 초 (예: 30분 = 1800)
    pub seconds: u32,
    /// 끝났을 때 알림음 (false면 깜빡임만). 파일에 없으면 칸별 기본값.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<bool>,
    /// 화면에 보이는지 (트레이 메뉴 "타이머 켜기/끄기"). 파일에 없으면 칸별 기본값.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl TimerConfig {
    pub fn sound(&self) -> bool {
        self.sound.unwrap_or(true)
    }

    pub fn enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

impl Default for Config {
    fn default() -> Self {
        let timer = |name: &str, seconds, sound, enabled| TimerConfig {
            name: name.to_owned(),
            seconds,
            sound: Some(sound),
            enabled: Some(enabled),
        };
        Self {
            volume: 60,
            vip_auto: false,
            card: None,
            anchor: None,
            window: None,
            position: None,
            timers: vec![
                timer("경험치 쿠폰", 30 * 60, true, true),
                timer("유부행", 20 * 60, true, false),
                // 룬은 15분 정각에 못 풀 때가 많아서 소리 없이 깜빡임만
                timer("룬 해제", 15 * 60, false, true),
                timer("야누스 재설치", 10 * 60, true, true),
                timer("파운틴 재설치", 55, true, false),
                timer("VIP 부스터", 60 + 50, true, true),
            ],
        }
    }
}

impl Config {
    /// 값 범위를 맞추고 타이머가 정확히 TIMER_COUNT개가 되게 한다 (모자라면 칸별 기본값으로 채움).
    fn normalized(mut self) -> Self {
        let defaults = Config::default().timers;
        // v0.1.0 형식(경험치·룬·야누스·VIP 4개): 유부행·파운틴 자리를 기본값으로 끼워 새 순서로
        if self.timers.len() == 4 {
            self.timers.insert(Slot::Union.index(), defaults[Slot::Union.index()].clone());
            self.timers.insert(Slot::Fountain.index(), defaults[Slot::Fountain.index()].clone());
        }
        self.timers.truncate(TIMER_COUNT);
        for d in defaults.iter().skip(self.timers.len()) {
            self.timers.push(d.clone());
        }
        for (t, d) in self.timers.iter_mut().zip(&defaults) {
            t.seconds = t.seconds.min(MAX_SECONDS);
            t.sound = t.sound.or(d.sound);
            t.enabled = t.enabled.or(d.enabled);
        }
        // 하나는 항상 보여야 한다
        if !self.timers.iter().any(TimerConfig::enabled) {
            self.timers[Slot::Exp.index()].enabled = Some(true);
        }
        self.volume = self.volume.min(100);

        // 예전 창 크기·위치 → 카드 크기·고정 꼭짓점. 예전 화면은 항상 2×2였고, 위치는 창 왼쪽 위였다.
        let legacy_card = self.window.take().map(|w| Grid { cols: 2, rows: 2 }.card_of_window(w.width, w.height));
        self.card = self.card.or(legacy_card).and_then(CardSize::sanitized);
        let legacy_anchor = self.position.take().map(|p| Anchor { corner: Corner::TopLeft, x: p.x, y: p.y });
        self.anchor = self.anchor.or(legacy_anchor).and_then(Anchor::sanitized);
        self
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str::<Config>(text).map(Config::normalized)
    }

    pub fn enabled(&self) -> [bool; TIMER_COUNT] {
        std::array::from_fn(|i| self.timers[i].enabled())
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

    const RUNE: usize = Slot::Rune.index();
    const VIP: usize = Slot::Vip.index();

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mca-test-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE_NAME)
    }

    #[test]
    fn defaults_match_spec() {
        let c = Config::default();
        let secs: Vec<u32> = c.timers.iter().map(|t| t.seconds).collect();
        assert_eq!(secs, vec![1800, 1200, 900, 600, 55, 110]);
        let sounds: Vec<bool> = c.timers.iter().map(TimerConfig::sound).collect();
        assert_eq!(sounds, vec![true, true, false, true, true, true]);
        assert_eq!(c.enabled(), [true, false, true, true, false, true]);
        assert!(!c.vip_auto);
        assert_eq!(c.card, None);
        assert_eq!(c.anchor, None);
    }

    #[test]
    fn partial_file_is_filled_and_clamped() {
        let c = Config::parse("volume = 250\n[[timers]]\nname = \"a\"\nseconds = 999999\n").unwrap();
        assert_eq!(c.volume, 100);
        assert_eq!(c.timers.len(), TIMER_COUNT);
        assert_eq!(c.timers[0].seconds, MAX_SECONDS);
        assert_eq!(c.timers[1], Config::default().timers[1]);
    }

    /// v0.1.0 파일: 타이머 4개가 새 자리로 옮겨지고(룬은 여전히 소리 없음), 창 크기·위치도 이어진다.
    #[test]
    fn v0_1_file_moves_to_the_new_order() {
        let old = r#"
volume = 40

[window]
width = 402
height = 266

[position]
x = 2150
y = 1100

[[timers]]
name = "경험치 쿠폰"
seconds = 1700

[[timers]]
name = "룬 해제"
seconds = 930

[[timers]]
name = "야누스 재설치"
seconds = 600

[[timers]]
name = "VIP 부스터"
seconds = 120
"#;
        let c = Config::parse(old).unwrap();
        let d = Config::default();
        assert_eq!(c.volume, 40);
        let names: Vec<&str> = c.timers.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["경험치 쿠폰", "유부행", "룬 해제", "야누스 재설치", "파운틴 재설치", "VIP 부스터"]);
        let secs: Vec<u32> = c.timers.iter().map(|t| t.seconds).collect();
        assert_eq!(secs, [1700, 1200, 930, 600, 55, 120]);
        assert!(!c.timers[RUNE].sound());
        assert!(c.timers[VIP].sound());
        assert_eq!(c.enabled(), d.enabled());
        assert!(!c.vip_auto);

        // 기본 배치(2×2)에서 예전과 같은 창 크기·같은 왼쪽 위 자리
        let card = c.card.unwrap();
        let (w, h) = Grid { cols: 2, rows: 2 }.window_of_card(card);
        assert!((w - 402.0).abs() < 0.01 && (h - 266.0).abs() < 0.01);
        assert_eq!(c.anchor, Some(Anchor { corner: Corner::TopLeft, x: 2150, y: 1100 }));

        // 저장하면 예전 항목은 사라지고 새 항목만 남는다
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("[window]") && !text.contains("[position]"));
        assert_eq!(Config::parse(&text).unwrap(), c);
    }

    #[test]
    fn explicit_settings_win_over_defaults() {
        let mut text = String::new();
        for i in 0..TIMER_COUNT {
            text += &format!("[[timers]]\nname=\"t{i}\"\nseconds=1\nsound={}\nenabled={}\n", i == RUNE, i != 0);
        }
        let c = Config::parse(&text).unwrap();
        assert!(!c.timers[0].sound());
        assert!(c.timers[RUNE].sound());
        assert_eq!(c.enabled(), [false, true, true, true, true, true]);
    }

    #[test]
    fn at_least_one_card_stays_enabled() {
        let mut text = String::new();
        for _ in 0..TIMER_COUNT {
            text += "[[timers]]\nname=\"t\"\nseconds=1\nenabled=false\n";
        }
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.enabled(), [true, false, false, false, false, false]);
    }

    #[test]
    fn card_size_is_clamped_and_garbage_dropped() {
        let c = Config::parse("[card]\nwidth = 10\nheight = 300.5\n").unwrap();
        assert_eq!(c.card, Some(CardSize { width: CardSize::min().width, height: 300.5 }));
        let c = Config::parse("[card]\nwidth = -5\nheight = 300\n").unwrap();
        assert_eq!(c.card, None);
    }

    #[test]
    fn anchor_reads_negative_and_drops_garbage() {
        // 왼쪽/위쪽에 있는 보조 모니터는 좌표가 음수다
        let c = Config::parse("[anchor]\ncorner = \"bottom-right\"\nx = -1500\ny = 20\n").unwrap();
        assert_eq!(c.anchor, Some(Anchor { corner: Corner::BottomRight, x: -1500, y: 20 }));
        let c = Config::parse("[anchor]\ncorner = \"top-left\"\nx = 99999999\ny = 0\n").unwrap();
        assert_eq!(c.anchor, None);
    }

    #[test]
    fn missing_file_uses_defaults_and_save_creates_it() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        let mut store = ConfigStore::load(path.clone());
        assert!(store.problem.is_none());
        assert_eq!(store.config, Config::default());
        assert!(!path.exists(), "loading must not create the file");

        store.config.timers[VIP].seconds = 120;
        store.config.timers[Slot::Union.index()].enabled = Some(true);
        store.config.vip_auto = true;
        store.config.card = CardSize { width: 200.0, height: 130.0 }.sanitized();
        store.config.anchor = Some(Anchor { corner: Corner::BottomLeft, x: -40, y: 900 });
        store.save().unwrap();
        let reloaded = ConfigStore::load(path.clone());
        assert_eq!(reloaded.config, store.config);
        let _ = std::fs::remove_file(&path);
    }

    /// 크기를 한 번도 안 바꾼 상태(card = None)로 저장해도 실패하지 않아야 한다.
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
