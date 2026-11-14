//! 작업표시줄 오른쪽 알림 영역 아이콘. 우클릭 메뉴에 Exit.

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// build.rs의 `set_icon`이 넣는 아이콘 리소스 ID
const ICON_RESOURCE_ID: u16 = 1;

/// 반환값을 살려 두는 동안만 아이콘이 보인다.
pub fn install() -> Option<TrayIcon> {
    let menu = Menu::new();
    let exit = MenuItem::new("Exit", true, None);
    menu.append(&exit).ok()?;

    let exit_id = exit.id().clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == exit_id {
            let _ = slint::quit_event_loop();
        }
    }));

    TrayIconBuilder::new()
        .with_icon(Icon::from_resource(ICON_RESOURCE_ID, None).ok()?)
        .with_tooltip("Maple Complex Alarm")
        .with_menu(Box::new(menu))
        .build()
        .ok()
}
