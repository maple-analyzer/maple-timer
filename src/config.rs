//! 실행 파일과 같은 폴더의 `config.toml`.
//! - 파일이 없으면 기본값으로 시작하고, 처음 저장할 때 만든다.
//! - 파일을 읽지 못하면(문법 오류 등) 기본값으로 시작하되, 사용자의 파일을 덮어쓰지 않는다.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::timer::MAX_SECONDS;

pub const TIMER_COUNT: usize = 4;
pub const FILE_NAME: &str = "config.toml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 알림음/효과음 볼륨 (0~100)
    pub volume: u8,
    pub timers: Vec<TimerConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerConfig {
    pub name: String,
    /// 총 초 (예: 30분 = 1800)
    pub seconds: u32,
}

impl Default for Config {
    fn default() -> Self {
        let timer = |name: &str, seconds| TimerConfig { name: name.to_owned(), seconds };
        Self {
            volume: 60,
            timers: vec![
                timer("경험치 쿠폰", 30 * 60),
                timer("룬 해제", 15 * 60),
                timer("야누스 재설치", 10 * 60),
                timer("VIP 부스터", 60 + 50),
            ],
        }
    }
}

impl Config {
    /// 값 범위를 맞추고 타이머가 정확히 4개가 되게 한다.
    fn normalized(mut self) -> Self {
        let defaults = Config::default().timers;
        self.timers.truncate(TIMER_COUNT);
        for d in defaults.into_iter().skip(self.timers.len()) {
            self.timers.push(d);
        }
        for t in &mut self.timers {
            t.seconds = t.seconds.min(MAX_SECONDS);
        }
        self.volume = self.volume.min(100);
        self
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str::<Config>(text).map(Config::normalized)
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
    }

    #[test]
    fn partial_file_is_filled_and_clamped() {
        let c = Config::parse("volume = 250\n[[timers]]\nname = \"a\"\nseconds = 999999\n").unwrap();
        assert_eq!(c.volume, 100);
        assert_eq!(c.timers.len(), TIMER_COUNT);
        assert_eq!(c.timers[0].seconds, MAX_SECONDS);
        assert_eq!(c.timers[1], Config::default().timers[1]);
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
        store.save().unwrap();
        let reloaded = ConfigStore::load(path.clone());
        assert_eq!(reloaded.config.timers[3].seconds, 120);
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
