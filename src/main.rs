#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cards;
mod config;
mod layout;
mod platform;
mod sound;
mod timer;
mod tray;

slint::include_modules!();

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::winit_030::winit;
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use windows_sys::Win32::Foundation::HWND;

use cards::Cards;
use config::{ConfigStore, Slot, TIMER_COUNT};
use layout::{Anchor, CardSize, Grid};
use sound::{Effect, Sound};

const TICK: Duration = Duration::from_millis(100);
/// 완료 카드 깜빡임 주기 = TICK × 5 = 0.5초
const BLINK_TICKS: u32 = 5;
/// 휠 조정 후 이 시간 동안 추가 조정이 없으면 config.toml 저장
const SAVE_DELAY: Duration = Duration::from_millis(800);

/// 트레이 메뉴에서 앱 상태에 따라 바뀌는 표시
#[derive(Clone, Copy, PartialEq)]
struct MenuState {
    /// "숨기기"를 누를 수 있는지
    hide: bool,
    /// 카드 항목마다 (체크 = 보임, 지금 누를 수 있음)
    cards: [(bool, bool); TIMER_COUNT],
    /// "모두 초기화"를 누를 수 있는지
    reset_all: bool,
}

struct App {
    cards: Cards,
    store: ConfigStore,
    sound: Sound,
    /// 화면에 보이는(켜진) 카드만, 칸 순서대로
    views: Rc<VecModel<TimerView>>,
    hwnd: Option<HWND>,
    tray: Option<tray::Tray>,
    /// 트레이 메뉴에 마지막으로 반영한 상태 (바뀐 항목만 다시 쓴다)
    menu_shown: Option<MenuState>,
    /// 트레이 메뉴 "숨기기"로 창을 숨겨 둔 상태 (끄면 잊는다. 다음에 켜면 늘 보인다)
    hidden: bool,
    save_pending: bool,
    blink_on: bool,
    blink_ticks: u32,
}

impl App {
    fn new(store: ConfigStore) -> Self {
        let presets = std::array::from_fn(|i| store.config.timers[i].seconds);
        let cards = Cards::new(presets, store.config.enabled());
        let sound = Sound::spawn(store.config.volume);
        let mut app = Self {
            cards,
            store,
            sound,
            views: Rc::new(VecModel::default()),
            hwnd: None,
            tray: None,
            menu_shown: None,
            hidden: false,
            save_pending: false,
            blink_on: false,
            blink_ticks: 0,
        };
        app.views = Rc::new(VecModel::from(app.views_now(Instant::now())));
        app
    }

    fn grid(&self) -> Grid {
        layout::arrange(self.cards.enabled()).0
    }

    /// 지금 쓰는 카드 한 장 크기: 저장된 크기(없으면 최소)를 최대 이하로.
    /// 저장된 값은 바꾸지 않는다 (해상도를 잠깐 낮춰도 원래 크기를 잃지 않게).
    fn card(&self) -> CardSize {
        capped_card(self.store.config.card, self.hwnd)
    }

    /// 창을 지금 카드 크기·켜진 줄 수에 맞는 크기로, 고정 꼭짓점 자리에 둔다.
    fn fit_window(&self) {
        if let Some(hwnd) = self.hwnd {
            platform::resize_around_anchor(hwnd, self.grid().window_of_card(self.card()), self.store.config.anchor);
        }
    }

    /// VIP 자동은 룬·VIP 카드가 둘 다 켜져 있어야 쓸 수 있다.
    fn vip_available(&self) -> bool {
        let on = self.cards.enabled();
        on[Slot::Rune.index()] && on[Slot::Vip.index()]
    }

    fn views_now(&self, now: Instant) -> Vec<TimerView> {
        let (_, cells) = layout::arrange(self.cards.enabled());
        cells.iter().enumerate().filter_map(|(i, cell)| cell.map(|(col, row)| self.view(i, col, row, now))).collect()
    }

    fn view(&self, i: usize, col: usize, row: usize, now: Instant) -> TimerView {
        let t = self.cards.timer(i);
        let (m, s) = timer::split_mm_ss(t.display_secs(now));
        TimerView {
            name: self.store.config.timers[i].name.as_str().into(),
            minutes: format!("{m:02}").into(),
            seconds: format!("{s:02}").into(),
            phase: ui_phase(t.phase()),
            can_run: t.can_run(now),
            slot: i as i32,
            col: col as i32,
            row: row as i32,
        }
    }

    /// 상태를 화면·소리·트레이 메뉴에 반영. 바뀐 카드만 다시 그린다.
    fn sync(&mut self, ui: &AppWindow, now: Instant) {
        let views = self.views_now(now);
        if self.views.row_count() != views.len() {
            self.views.set_vec(views);
        } else {
            for (j, view) in views.into_iter().enumerate() {
                if self.views.row_data(j).as_ref() != Some(&view) {
                    self.views.set_row_data(j, view);
                }
            }
        }

        // 알림은 두 가지로 나뉜다: 깜빡임(끝난 칸 전부) + 소리(소리 켜진 칸만, 몇 개든 한 줄기).
        // 꺼진 카드는 항상 처음 상태라서 여기에 걸리지 않는다.
        let timers = self.cards.timers();
        let finished = |i: &usize| timers[*i].phase() == timer::Phase::Finished;
        let any_finished = (0..TIMER_COUNT).any(|i| finished(&i));
        let any_audible = (0..TIMER_COUNT).filter(finished).any(|i| self.store.config.timers[i].sound());
        self.sound.set_alarm(any_audible);

        if any_finished {
            self.blink_ticks += 1;
            if self.blink_ticks >= BLINK_TICKS {
                self.blink_ticks = 0;
                self.blink_on = !self.blink_on;
            }
        } else {
            self.blink_ticks = 0;
            self.blink_on = false;
        }
        ui.set_blink(self.blink_on);
        self.update_tray(false);
    }

    /// 트레이 메뉴의 체크·회색 표시를 맞춘다. `force`면 바뀌지 않은 항목도 다시 쓴다
    /// (메뉴는 누르는 순간 체크를 스스로 뒤집으므로, 거절한 클릭 뒤에는 되돌려야 한다).
    fn update_tray(&mut self, force: bool) {
        let Some(tray) = &self.tray else { return };
        let enabled = self.cards.enabled();
        let state = MenuState {
            hide: self.can_hide(),
            cards: std::array::from_fn(|i| (enabled[i], self.cards.can_toggle(i))),
            reset_all: self.cards.can_reset_all(),
        };
        let shown = if force { None } else { self.menu_shown };
        if shown.map(|s| s.hide) != Some(state.hide) {
            tray.set_hide(state.hide);
        }
        for (i, &(checked, clickable)) in state.cards.iter().enumerate() {
            if shown.map(|s| s.cards[i]) != Some(state.cards[i]) {
                tray.set_card(i, checked, clickable);
            }
        }
        if shown.map(|s| s.reset_all) != Some(state.reset_all) {
            tray.set_reset_all(state.reset_all);
        }
        self.menu_shown = Some(state);
    }

    /// 끝나는 순간 바로 눈에 띄게 (다음 깜빡임 주기를 기다리지 않음)
    fn flash_now(&mut self) {
        self.blink_on = true;
        self.blink_ticks = 0;
    }

    fn tick(&mut self, ui: &AppWindow) {
        if self.hwnd.is_none() {
            // winit 창은 이벤트 루프가 돈 뒤에 생기므로 처음 몇 틱 안에 잡는다.
            if let Some(hwnd) = platform::hwnd_of(ui.window()) {
                platform::make_overlay(hwnd);
                self.hwnd = Some(hwnd);
                self.fit_window();
            }
        }

        let now = Instant::now();
        if self.cards.tick(now) {
            self.flash_now();
        }
        self.sync(ui, now);
    }

    fn on_action(&mut self, ui: &AppWindow, index: usize, action: timer::Action) {
        let now = Instant::now();
        let Some(pressed) = self.cards.press(index, action, self.store.config.vip_auto, now) else {
            return;
        };
        // 효과음을 먼저 보낸다. 알림 켜기/끄기는 사운드 스레드가 효과음 직후에 반영한다.
        self.sound.effect(match action {
            timer::Action::Start | timer::Action::Resume | timer::Action::Repeat => Effect::Rise,
            timer::Action::Stop | timer::Action::Reset => Effect::Fall,
        });
        if pressed.vip_alerted {
            self.flash_now();
        }
        self.sync(ui, now);
    }

    /// 트레이 메뉴 "맨 위로 꺼내기": 다른 창 뒤에 가려졌거나 숨겨 둔 창을 다시 맨 위에 보이게.
    fn bring_to_top(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        platform::bring_to_top(hwnd);
        self.hidden = false;
        self.update_tray(false);
    }

    /// 숨기기는 모든 카드가 처음 상태일 때만 된다 (칸 끄기와 같은 규칙).
    /// 숨긴 창에서는 아무것도 시작할 수 없으니, 숨긴 동안 도는 타이머·알림·다시 그릴 것이 없다.
    /// 멈추기만 하고 숨기면 안 되는 이유: 게임 속 버프는 계속 흘러가서, 다시 보일 때 시간이 어긋난다.
    fn can_hide(&self) -> bool {
        !self.hidden && !self.cards.can_reset_all()
    }

    /// 트레이 메뉴 "숨기기". 메뉴를 열어 둔 사이에 타이머를 시작했을 수 있으니 여기서 다시 확인한다.
    fn hide(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        if !self.can_hide() {
            self.update_tray(true);
            return;
        }
        platform::hide(hwnd);
        self.hidden = true;
        self.update_tray(false);
    }

    /// 트레이 메뉴 "모두 초기화": 켜진 카드를 전부 멈추고 처음 상태로.
    /// 메뉴를 열어 둔 사이에 이미 전부 처음 상태가 됐으면 아무것도 안 하고 회색 표시만 맞춘다.
    fn reset_all(&mut self, ui: &AppWindow) {
        let now = Instant::now();
        if !self.cards.reset_all(now) {
            self.update_tray(true);
            return;
        }
        self.sound.effect(Effect::Fall);
        self.sync(ui, now);
    }

    /// 설정값이 바뀌어 저장이 필요하면 true
    fn on_adjust(&mut self, ui: &AppWindow, index: usize, delta: i32) -> bool {
        let now = Instant::now();
        let Some(changed) = self.cards.adjust(index, delta, now) else {
            return false;
        };
        self.sync(ui, now);
        if changed == timer::Adjusted::Preset {
            self.store.config.timers[index].seconds = self.cards.timer(index).preset();
            self.save_pending = true;
            return true;
        }
        false
    }

    fn toggle_vip_auto(&mut self, ui: &AppWindow) {
        if !self.vip_available() {
            return;
        }
        let on = !self.store.config.vip_auto;
        self.store.config.vip_auto = on;
        ui.set_vip_auto(on);
        self.save_now();
    }

    /// 트레이 메뉴 "타이머 켜기/끄기". 메뉴를 열어 둔 사이에 상태가 바뀌었을 수 있으니 여기서 다시 확인한다.
    /// 카드 크기와 고정 꼭짓점은 그대로 두고 창만 늘이거나 줄인다 (그래서 다시 누르면 정확히 원래대로).
    fn toggle_card(&mut self, ui: &AppWindow, index: usize) {
        if !self.cards.toggle(index) {
            self.update_tray(true);
            return;
        }
        self.store.config.timers[index].enabled = Some(self.cards.enabled()[index]);
        self.apply_layout(ui);
        self.fit_window();
        self.sync(ui, Instant::now());
        self.save_now();
    }

    /// 켜진 카드에 따라 정해지는 화면 값들
    fn apply_layout(&self, ui: &AppWindow) {
        let grid = self.grid();
        ui.set_cols(grid.cols as i32);
        ui.set_rows(grid.rows as i32);
        ui.set_vip_available(self.vip_available());
    }

    /// 창을 옮기거나 크기를 바꾼 드래그가 끝난 순간(버튼을 놓을 때) 한 번만 저장한다. 바뀐 게 없으면 저장하지 않는다.
    /// 옮기기만 했으면 카드 크기는 그대로 둔다. 크기를 바꿨으면 창 크기에서 카드 크기를 구하고(최대 이하로),
    /// 창을 그 카드 크기에 딱 맞춘다. 그래야 카드를 켜고 꺼도 정확히 같은 크기로 돌아온다.
    fn save_window_placement(&mut self, resized: bool) {
        let Some(hwnd) = self.hwnd else { return };
        let config = &self.store.config;
        let card = if resized {
            let (w, h) = platform::window_size_logical(hwnd);
            self.grid().card_of_window(w, h).sanitized().map(|c| c.limited(max_card(Some(hwnd)))).or(config.card)
        } else {
            config.card
        };
        let anchor = Some(platform::anchor_of(hwnd));
        if card != config.card || anchor != config.anchor {
            self.store.config.card = card;
            self.store.config.anchor = anchor;
            self.save_now();
        }
        if resized {
            self.fit_window();
        }
    }

    fn save_now(&mut self) {
        self.save_pending = false;
        let _ = self.store.save();
    }

    fn save_if_pending(&mut self) {
        if self.save_pending {
            self.save_now();
        }
    }
}

fn ui_phase(p: timer::Phase) -> Phase {
    match p {
        timer::Phase::Idle => Phase::Idle,
        timer::Phase::Running => Phase::Running,
        timer::Phase::Paused => Phase::Paused,
        timer::Phase::Finished => Phase::Finished,
    }
}

fn core_action(a: TimerAction) -> timer::Action {
    match a {
        TimerAction::Start => timer::Action::Start,
        TimerAction::Stop => timer::Action::Stop,
        TimerAction::Resume => timer::Action::Resume,
        TimerAction::Reset => timer::Action::Reset,
        TimerAction::Repeat => timer::Action::Repeat,
    }
}

/// 6칸이 다 켜져도 창이 화면의 4분의 1 이하가 되는 카드 크기
fn max_card(hwnd: Option<HWND>) -> CardSize {
    CardSize::max_for(platform::work_area_logical(hwnd))
}

/// 저장된 카드 크기(없으면 최소)를 최대 이하로
fn capped_card(saved: Option<CardSize>, hwnd: Option<HWND>) -> CardSize {
    saved.unwrap_or_else(CardSize::min).limited(max_card(hwnd))
}

fn select_backend(size: (f32, f32), anchor: Option<Anchor>) -> Result<(), slint::PlatformError> {
    let (x, y) = platform::initial_position(size, anchor);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(move |attrs| {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs
                // 처음 뜰 때도 활성화하지 않는다 (게임 포커스 유지)
                .with_active(false)
                .with_skip_taskbar(true)
                .with_inner_size(winit::dpi::LogicalSize::new(size.0, size.1))
                .with_position(winit::dpi::PhysicalPosition::new(x, y))
        })
        .select()
}

fn main() -> Result<(), slint::PlatformError> {
    if !platform::acquire_single_instance() {
        return Ok(());
    }

    let store = ConfigStore::load_beside_exe();
    let grid = layout::arrange(store.config.enabled()).0;
    let size = grid.window_of_card(capped_card(store.config.card, None));
    select_backend(size, store.config.anchor)?;
    let ui = AppWindow::new()?;
    ui.window().set_size(slint::LogicalSize::new(size.0, size.1));
    if let Some(problem) = &store.problem {
        ui.set_notice(problem.as_str().into());
    }
    ui.set_vip_auto(store.config.vip_auto);
    let names: Vec<String> = store.config.timers.iter().map(|t| t.name.clone()).collect();

    let app = Rc::new(RefCell::new(App::new(store)));
    app.borrow().apply_layout(&ui);
    ui.set_timers(ModelRc::from(app.borrow().views.clone()));

    let save_timer = Rc::new(Timer::default());

    ui.on_action({
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move |index, action| {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().on_action(&ui, index as usize, core_action(action));
            }
        }
    });

    ui.on_adjust({
        let (app, ui_weak, save_timer) = (app.clone(), ui.as_weak(), save_timer.clone());
        move |index, delta| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if app.borrow_mut().on_adjust(&ui, index as usize, delta) {
                let app = app.clone();
                save_timer.start(TimerMode::SingleShot, SAVE_DELAY, move || app.borrow_mut().save_if_pending());
            }
        }
    });

    ui.on_toggle_vip_auto({
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().toggle_vip_auto(&ui);
            }
        }
    });

    ui.on_toggle_card({
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move |index| {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().toggle_card(&ui, index as usize);
            }
        }
    });

    ui.on_reset_all({
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().reset_all(&ui);
            }
        }
    });

    ui.on_bring_to_top({
        let app = app.clone();
        move || app.borrow_mut().bring_to_top()
    });

    ui.on_hide_window({
        let app = app.clone();
        move || app.borrow_mut().hide()
    });

    let chrome = ui.global::<Chrome>();
    // 드래그 시작만 Slint에서 받고, 이후 추적·종료는 Win32 서브클래스가 처리한다
    // (커서가 창 밖으로 나가도 끊기지 않게).
    chrome.on_drag_start({
        let app = app.clone();
        move |kind| {
            let app = app.borrow();
            let Some(hwnd) = app.hwnd else { return };
            let grid = app.grid();
            platform::begin_drag(hwnd, kind, grid.min_window(), grid.window_of_card(max_card(Some(hwnd))));
        }
    });
    platform::on_drag_finished({
        let app = app.clone();
        move |resized| app.borrow_mut().save_window_placement(resized)
    });
    chrome.on_close(|| {
        let _ = slint::quit_event_loop();
    });

    let tick_timer = Timer::default();
    let start_ticking = {
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().tick(&ui);
            }
        }
    };
    tick_timer.start(TimerMode::Repeated, TICK, start_ticking.clone());
    Timer::single_shot(Duration::ZERO, start_ticking);

    // 트레이 메뉴는 다른 스레드에서 올 수 있으므로, 여기 넘기는 함수는 창 핸들(ui_weak)만 들고 UI 스레드에서 실행된다.
    let tray = tray::install(
        &names,
        {
            let ui_weak = ui.as_weak();
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.invoke_bring_to_top();
                }
            }
        },
        {
            let ui_weak = ui.as_weak();
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.invoke_hide_window();
                }
            }
        },
        {
            let ui_weak = ui.as_weak();
            move |index| {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.invoke_toggle_card(index as i32);
                }
            }
        },
        {
            let ui_weak = ui.as_weak();
            move || {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.invoke_reset_all();
                }
            }
        },
    );
    app.borrow_mut().tray = tray;
    app.borrow_mut().update_tray(true);

    ui.show()?;
    slint::run_event_loop()?;

    app.borrow_mut().save_if_pending();
    Ok(())
}
