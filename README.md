# maple-complex-alarm

MapleStory 보조용 2×2 독립 타이머 (Rust + Slint, Windows 전용).

| 타이머 | 기본값 |
|---|---|
| 경험치 쿠폰 | 30:00 |
| 룬 해제 | 15:00 |
| 야누스 재설치 | 10:00 |
| VIP 부스터 | 01:50 |

## 빌드

```powershell
cargo build --release      # → target\release\maple-complex-alarm.exe
cargo test                 # 타이머 상태머신 / 설정 파일 테스트
```

디버그 빌드는 콘솔 창이 함께 뜨고, 릴리스 빌드는 뜨지 않는다.

## 동작

- 창은 항상 위, 클릭·드래그해도 포커스를 가져가지 않음, 작업표시줄·Alt+Tab에 안 나옴
- 시작 위치: 화면 우하단 (위치·크기는 저장하지 않음)
- 이동: 빈 곳 아무 데나 잡고 드래그 / 크기: 네 모서리 드래그 (실제 마우스로 확인 필요)
- 상태: 대기 [시작] → 진행 [중지] → 정지 [재개][초기화] / 0 도달 → 완료 [반복][초기화]
- 시간 수정: 대기·정지 상태에서 분/초 칸 위에서 휠 (분 ±60초, 초 ±1초, 0~99:59)
  - 대기 상태 수정 → 설정값이 바뀌고 `config.toml`에 저장
  - 정지 상태 수정 → 남은 시간만 바뀜 (초기화하면 설정값으로)
- 완료: 카드 깜빡임 + 알림음 (여러 개 완료돼도 소리는 한 줄기)
- 효과음: 시작·재개·반복 = 상승음, 중지·초기화 = 하강음
- 종료: 제목줄 × 또는 트레이 아이콘 우클릭 → Exit

## 설정 (`config.toml`, exe와 같은 폴더)

없으면 기본값으로 시작하고, 휠로 설정값을 처음 바꿀 때 만들어진다.
파일에 문법 오류가 있으면 기본값으로 실행하고 제목줄에 안내를 띄우며, 그 파일은 덮어쓰지 않는다.

```toml
volume = 60          # 0~100, 이 프로그램의 소리만

[[timers]]
name = "경험치 쿠폰"
seconds = 1800       # 총 초

# ... 4개
```

## 구조

```
src/
  main.rs      UI ↔ 로직 연결, 틱(100ms), 저장 디바운스
  timer.rs     UI 무관 카운트다운 상태머신 (Instant 기준) + 테스트
  config.rs    config.toml 로드/저장 + 테스트
  sound.rs     사운드 전용 스레드 (사인파 PCM, PlaySound)
  platform.rs  Win32: 포커스 안 뺏는 창, 이동/크기 조절, 단일 인스턴스
  tray.rs      트레이 아이콘 + Exit 메뉴
ui/
  app.slint         창, 제목줄, 2×2 배치, 모서리 손잡이
  timer_card.slint  재사용 타이머 카드
  widgets.slint     버튼, 시간 칸(휠), 드래그 영역
  palette.slint     Catppuccin Mocha
assets/        icon.ico, app.manifest(DPI), catppuccin-palette.json(원본)
```
