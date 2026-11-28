#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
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

use config::{ConfigStore, MIN_WINDOW, RUNE, TIMER_COUNT, VIP, WindowPos, WindowSize};
use sound::{Effect, Sound};
use timer::Countdown;

/// ui/app.slint의 base-width/base-height와 같은 값 (저장된 크기가 없을 때)
const BASE_SIZE: (f32, f32) = (260.0, 180.0);
const TICK: Duration = Duration::from_millis(100);
/// 완료 카드 깜빡임 주기 = TICK × 5 = 0.5초
const BLINK_TICKS: u32 = 5;
/// 휠 조정 후 이 시간 동안 추가 조정이 없으면 config.toml 저장
const SAVE_DELAY: Duration = Duration::from_millis(800);

struct App {
    timers: Vec<Countdown>,
    store: ConfigStore,
    sound: Sound,
    views: Rc<VecModel<TimerView>>,
    hwnd: Option<HWND>,
    save_pending: bool,
    blink_on: bool,
    blink_ticks: u32,
}

impl App {
    fn new(store: ConfigStore) -> Self {
        let timers: Vec<Countdown> = store.config.timers.iter().map(|t| Countdown::new(t.seconds)).collect();
        let sound = Sound::spawn(store.config.volume);
        let mut app = Self {
            timers,
            store,
            sound,
            views: Rc::new(VecModel::default()),
            hwnd: None,
            save_pending: false,
            blink_on: false,
            blink_ticks: 0,
        };
        let now = Instant::now();
        let views: Vec<TimerView> = (0..TIMER_COUNT).map(|i| app.view(i, now)).collect();
        app.views = Rc::new(VecModel::from(views));
        app
    }

    fn view(&self, i: usize, now: Instant) -> TimerView {
        let t = &self.timers[i];
        let (m, s) = timer::split_mm_ss(t.display_secs(now));
        TimerView {
            name: self.store.config.timers[i].name.as_str().into(),
            minutes: format!("{m:02}").into(),
            seconds: format!("{s:02}").into(),
            phase: ui_phase(t.phase()),
            can_run: t.can_run(now),
        }
    }

    /// 상태를 화면·소리에 반영. 바뀐 카드만 다시 그린다.
    fn sync(&mut self, ui: &AppWindow, now: Instant) {
        for i in 0..TIMER_COUNT {
            let view = self.view(i, now);
            if self.views.row_data(i).as_ref() != Some(&view) {
                self.views.set_row_data(i, view);
            }
        }

        // 알림은 두 가지로 나뉜다: 깜빡임(끝난 칸 전부) + 소리(소리 켜진 칸만, 몇 개든 한 줄기)
        let finished = |i: &usize| self.timers[*i].phase() == timer::Phase::Finished;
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
                platform::make_overlay(hwnd, self.store.config.position);
                self.hwnd = Some(hwnd);
            }
        }

        let now = Instant::now();
        let mut newly_finished = false;
        for t in &mut self.timers {
            newly_finished |= t.tick(now);
        }
        if newly_finished {
            self.flash_now();
        }
        self.sync(ui, now);
    }

    fn on_action(&mut self, ui: &AppWindow, index: usize, action: timer::Action) {
        let now = Instant::now();
        if !self.timers[index].apply(action, now) {
            return;
        }
        // 효과음을 먼저 보낸다. 알림 켜기/끄기는 사운드 스레드가 효과음 직후에 반영한다.
        self.sound.effect(match action {
            timer::Action::Start | timer::Action::Resume | timer::Action::Repeat => Effect::Rise,
            timer::Action::Stop | timer::Action::Reset => Effect::Fall,
        });

        // VIP 자동 알림: 룬을 새로 풀었을 때(시작/반복)만. 재개는 새로 푼 게 아니라서 제외.
        let rune_released = index == RUNE && matches!(action, timer::Action::Start | timer::Action::Repeat);
        if rune_released && self.store.config.vip_auto && self.timers[VIP].alert_now() {
            self.flash_now();
        }
        self.sync(ui, now);
    }

    /// 설정값이 바뀌어 저장이 필요하면 true
    fn on_adjust(&mut self, ui: &AppWindow, index: usize, delta: i32) -> bool {
        let now = Instant::now();
        let Some(changed) = self.timers[index].adjust(delta, now) else {
            return false;
        };
        self.sync(ui, now);
        if changed == timer::Adjusted::Preset {
            self.store.config.timers[index].seconds = self.timers[index].preset();
            self.save_pending = true;
            return true;
        }
        false
    }

    fn toggle_vip_auto(&mut self, ui: &AppWindow) {
        let on = !self.store.config.vip_auto;
        self.store.config.vip_auto = on;
        ui.set_vip_auto(on);
        self.save_now();
    }

    /// 이동/크기 조절을 마친 순간(버튼을 놓을 때) 한 번만 저장한다. 바뀐 게 없으면 저장하지 않는다.
    fn save_window_placement(&mut self, ui: &AppWindow) {
        let window = ui.window();
        let logical = window.size().to_logical(window.scale_factor());
        let size = WindowSize::new(logical.width, logical.height).or(self.store.config.window);
        let position = self.hwnd.map(platform::window_position).or(self.store.config.position);
        if size != self.store.config.window || position != self.store.config.position {
            self.store.config.window = size;
            self.store.config.position = position;
            self.save_now();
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

/// 시작 크기 (논리 px): 저장된 크기를 최소 크기 ~ 화면 작업 영역 사이로 맞춘다.
fn start_size(saved: Option<WindowSize>) -> (f32, f32) {
    let (w, h) = saved.map_or(BASE_SIZE, |s| (s.width, s.height));
    let (max_w, max_h) = platform::work_area_logical();
    (w.min(max_w).max(MIN_WINDOW.0), h.min(max_h).max(MIN_WINDOW.1))
}

fn select_backend(size: (f32, f32), saved_pos: Option<WindowPos>) -> Result<(), slint::PlatformError> {
    let (x, y) = platform::initial_position(size.0, size.1, saved_pos);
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
    let size = start_size(store.config.window);
    select_backend(size, store.config.position)?;
    let ui = AppWindow::new()?;
    ui.window().set_size(slint::LogicalSize::new(size.0, size.1));
    if let Some(problem) = &store.problem {
        ui.set_notice(problem.as_str().into());
    }
    ui.set_vip_auto(store.config.vip_auto);

    let app = Rc::new(RefCell::new(App::new(store)));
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

    let chrome = ui.global::<Chrome>();
    // 드래그 시작만 Slint에서 받고, 이후 추적·종료는 Win32 서브클래스가 처리한다
    // (커서가 창 밖으로 나가도 끊기지 않게).
    chrome.on_drag_start({
        let app = app.clone();
        move |kind| {
            let Some(hwnd) = app.borrow().hwnd else { return };
            platform::begin_drag(hwnd, kind, MIN_WINDOW);
        }
    });
    platform::on_drag_finished({
        let (app, ui_weak) = (app.clone(), ui.as_weak());
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                app.borrow_mut().save_window_placement(&ui);
            }
        }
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

    let _tray = tray::install({
        let ui_weak = ui.as_weak();
        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(hwnd) = platform::hwnd_of(ui.window()) {
                platform::bring_to_top(hwnd);
            }
        }
    });

    ui.show()?;
    slint::run_event_loop()?;

    app.borrow_mut().save_if_pending();
    Ok(())
}
