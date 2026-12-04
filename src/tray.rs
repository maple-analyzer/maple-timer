//! 작업표시줄 오른쪽 알림 영역 아이콘. 메뉴에 맨 위로 꺼내기, 숨기기, 타이머 켜기/끄기 ▸, 창 배열 ▸, 모두 초기화, 종료.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::arrange::{self, Target};

/// build.rs의 `set_icon`이 넣는 아이콘 리소스 ID
const ICON_RESOURCE_ID: u16 = 1;

/// 살려 두는 동안만 아이콘이 보인다.
pub struct Tray {
    _icon: TrayIcon,
    hide: MenuItem,
    cards: Vec<CheckMenuItem>,
    reset_all: MenuItem,
}

impl Tray {
    /// i번 카드 항목을 앱 상태에 맞춘다 (UI 스레드에서).
    /// 체크 = 화면에 보임, `clickable` = 지금 켜고 끌 수 있음 (아니면 Windows가 회색으로 그린다).
    pub fn set_card(&self, i: usize, checked: bool, clickable: bool) {
        if let Some(item) = self.cards.get(i) {
            item.set_checked(checked);
            item.set_enabled(clickable);
        }
    }

    /// "숨기기"를 지금 누를 수 있는지 (이미 숨겼으면 회색).
    pub fn set_hide(&self, clickable: bool) {
        self.hide.set_enabled(clickable);
    }

    /// "모두 초기화"를 지금 누를 수 있는지 (전부 처음 상태면 회색).
    pub fn set_reset_all(&self, clickable: bool) {
        self.reset_all.set_enabled(clickable);
    }
}

/// 네 함수는 메뉴를 누르면 UI 스레드(이벤트 루프)에서 실행된다.
/// - `bring_to_top`: "맨 위로 꺼내기" (숨겨 둔 창도 다시 보이게)
/// - `hide`: "숨기기"
/// - `toggle_card(i)`: "타이머 켜기/끄기"의 i번째 항목. 체크 표시는 앱이 `Tray::set_card`로 맞춘다.
///   메뉴를 열어 둔 사이에 상태가 바뀔 수 있으므로, 앱이 누른 순간 다시 확인한다.
/// - `reset_all`: "모두 초기화"
///
/// "창 배열" 항목은 앱 상태와 무관해서 여기서 바로 `arrange::start`를 부른다.
pub fn install(
    names: &[String],
    bring_to_top: impl Fn() + Clone + Send + Sync + 'static,
    hide: impl Fn() + Clone + Send + Sync + 'static,
    toggle_card: impl Fn(usize) + Clone + Send + Sync + 'static,
    reset_all: impl Fn() + Clone + Send + Sync + 'static,
) -> Option<Tray> {
    let menu = Menu::new();
    // 창은 클릭해도 활성화되지 않고 작업표시줄·Alt+Tab에도 없어서,
    // 다른 창에 가려지면 여기서만 다시 꺼낼 수 있다.
    let to_top = MenuItem::new("맨 위로 꺼내기", true, None);
    let hide_item = MenuItem::new("숨기기", true, None);
    let cards_menu = Submenu::new("타이머 켜기/끄기", true);
    let cards: Vec<CheckMenuItem> = names.iter().map(|name| CheckMenuItem::new(name, true, false, None)).collect();
    for item in &cards {
        cards_menu.append(item).ok()?;
    }
    // 창은 언제든 생기고 없어지므로 회색으로 만들지 않는다 (해당 창이 없으면 메이플만 정리된다).
    let arrange_menu = Submenu::new("창 배열", true);
    let arrange_items: Vec<MenuItem> = Target::ALL.iter().map(|t| MenuItem::new(t.label(), true, None)).collect();
    for item in &arrange_items {
        arrange_menu.append(item).ok()?;
    }
    let reset_item = MenuItem::new("모두 초기화", false, None);
    let exit = MenuItem::new("종료", true, None);
    menu.append(&to_top).ok()?;
    menu.append(&hide_item).ok()?;
    menu.append(&cards_menu).ok()?;
    menu.append(&arrange_menu).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&reset_item).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&exit).ok()?;

    let (to_top_id, hide_id) = (to_top.id().clone(), hide_item.id().clone());
    let (reset_id, exit_id) = (reset_item.id().clone(), exit.id().clone());
    let card_ids: Vec<_> = cards.iter().map(|item| item.id().clone()).collect();
    let arrange_ids: Vec<_> = arrange_items.iter().map(|item| item.id().clone()).collect();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == to_top_id {
            let _ = slint::invoke_from_event_loop(bring_to_top.clone());
        } else if event.id == hide_id {
            let _ = slint::invoke_from_event_loop(hide.clone());
        } else if let Some(i) = card_ids.iter().position(|id| *id == event.id) {
            let toggle = toggle_card.clone();
            let _ = slint::invoke_from_event_loop(move || toggle(i));
        } else if let Some(i) = arrange_ids.iter().position(|id| *id == event.id) {
            arrange::start(Target::ALL[i]);
        } else if event.id == reset_id {
            let _ = slint::invoke_from_event_loop(reset_all.clone());
        } else if event.id == exit_id {
            let _ = slint::quit_event_loop();
        }
    }));

    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(ICON_RESOURCE_ID, None).ok()?)
        .with_tooltip("메이플 재획용 타이머")
        .with_menu(Box::new(menu))
        .build()
        .ok()?;
    Some(Tray { _icon: icon, hide: hide_item, cards, reset_all: reset_item })
}
