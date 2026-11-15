# maple-timer (메이플 재획용 타이머)

MapleStory 보조용 2×2 독립 타이머 (Rust + Slint, Windows 전용).

| 타이머 | 기본값 | 끝나면 |
|---|---|---|
| 경험치 쿠폰 | 30:00 | 깜빡임 + 소리 |
| 룬 해제 | 15:00 | 깜빡임만 |
| 야누스 재설치 | 10:00 | 깜빡임 + 소리 |
| VIP 부스터 | 01:50 | 깜빡임 + 소리 |

할 일 / 바뀐 점은 [todo.md](todo.md).

## 빌드

```powershell
cargo build --release      # → target\release\maple-timer.exe (실행 중이면 먼저 종료)
cargo test                 # 타이머 상태머신 / 설정 파일 / 크기 계산 테스트
```

디버그 빌드는 콘솔 창이 함께 뜨고, 릴리스 빌드는 뜨지 않는다.

## 릴리스

`Cargo.toml`의 `version`을 올려서 main에 push하면 GitHub Actions(`.github/workflows/release.yml`)가
테스트·릴리스 빌드 후 `v{version}` 초안을 만들고 `maple-timer.exe`를 첨부한다.
초안이 있는 상태에서 다시 push하면 exe만 최신 커밋 빌드로 교체된다. 게시는 패치노트 확인 후 수동.

## 동작

- 창은 항상 위, 클릭·드래그해도 포커스를 가져가지 않음, 작업표시줄·Alt+Tab에 안 나옴
- 시작 위치: 화면 우하단 (위치는 저장하지 않음). 크기는 마지막 크기로 시작
- 이동: 빈 곳 아무 데나 잡고 드래그 / 크기: 네 모서리 드래그, Shift를 누르고 끌면 비율 유지
  - 크기는 모서리에서 버튼을 놓을 때 한 번 `config.toml`에 저장
- 상태: 대기 [시작] → 진행 [중지] → 정지 [재개][초기화] / 0 도달 → 완료 [반복][초기화]
  - 버튼 자리는 항상 2개 폭으로 고정 (상태가 바뀌어도 크기 변화 없음)
- 시간 수정: 대기·정지 상태에서 분/초 칸 위에서 휠 (분 ±60초, 초 ±1초, 0~99:59)
  - 마우스를 올리면 회색 배경 + 위아래 꺾쇠 표시
  - 대기 상태 수정 → 설정값이 바뀌고 `config.toml`에 저장
  - 정지 상태 수정 → 남은 시간만 바뀜 (초기화하면 설정값으로)
- 완료: 카드 깜빡임 + (소리 켜진 타이머만) 알림음. 여러 개 완료돼도 소리는 한 줄기
- VIP 자동 (제목줄 체크): 룬 해제를 시작/반복하면 VIP 부스터 칸이 바로 완료(알림) 상태가 됨
  - 룬 [재개]는 해당 없음, VIP가 이미 진행 중이면 그대로 둠
- 효과음: 시작·재개·반복 = 상승음, 중지·초기화 = 하강음
- 종료: 제목줄 × 또는 트레이 아이콘 우클릭 → Exit

## 설정 (`config.toml`, exe와 같은 폴더)

없으면 기본값으로 시작하고, 설정을 처음 바꿀 때 만들어진다.
파일에 문법 오류가 있으면 기본값으로 실행하고 제목줄에 안내를 띄우며, 그 파일은 덮어쓰지 않는다.
예전 형식 파일(아래 새 항목이 없는 파일)도 그대로 읽는다.

```toml
volume = 60          # 0~100, 이 프로그램의 소리만
vip_auto = false     # 제목줄 [VIP 자동]

[window]             # 마지막 창 크기 (논리 px), 자동 저장
width = 260
height = 180

[[timers]]
name = "경험치 쿠폰"
seconds = 1800       # 총 초
sound = true         # false면 끝났을 때 깜빡임만 (룬 해제 기본값 false)

# ... 4개 (순서 = 화면 배치: 왼위, 오른위, 왼아래, 오른아래)
# 2번째 칸 = 룬, 4번째 칸 = VIP (VIP 자동 기준)
```

## 구조

```
src/
  main.rs      UI ↔ 로직 연결, 틱(100ms), 저장, VIP 자동
  timer.rs     UI 무관 카운트다운 상태머신 (Instant 기준) + 테스트
  config.rs    config.toml 로드/저장 + 테스트
  sound.rs     사운드 전용 스레드 (사인파 PCM, PlaySound)
  platform.rs  Win32: 포커스 안 뺏는 창, 이동/크기 조절(Shift 비율), 단일 인스턴스
  tray.rs      트레이 아이콘 + Exit 메뉴
ui/
  app.slint         창, 제목줄, 2×2 배치(고정 좌표), 모서리 손잡이
  timer_card.slint  재사용 타이머 카드
  widgets.slint     버튼, 시간 칸(휠·꺾쇠), 체크 칸, 드래그 영역
  palette.slint     Catppuccin Mocha
assets/        icon.ico, app.manifest(DPI), catppuccin-palette.json(원본)
```
