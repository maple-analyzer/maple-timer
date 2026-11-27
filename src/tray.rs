//! 작업표시줄 오른쪽 알림 영역 아이콘. 메뉴에 Bring to Top, Exit.

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// build.rs의 `set_icon`이 넣는 아이콘 리소스 ID
const ICON_RESOURCE_ID: u16 = 1;

/// 반환값을 살려 두는 동안만 아이콘이 보인다.
/// `bring_to_top`: "Bring to Top"을 누르면 UI 스레드에서 실행된다.
pub fn install(bring_to_top: impl Fn() + Clone + Send + Sync + 'static) -> Option<TrayIcon> {
    let menu = Menu::new();
    // 창은 클릭해도 활성화되지 않고 작업표시줄·Alt+Tab에도 없어서,
    // 다른 창에 가려지면 여기서만 다시 꺼낼 수 있다.
    let to_top = MenuItem::new("Bring to Top", true, None);
    let exit = MenuItem::new("Exit", true, None);
    menu.append(&to_top).ok()?;
    menu.append(&exit).ok()?;

    let (to_top_id, exit_id) = (to_top.id().clone(), exit.id().clone());
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == to_top_id {
            let _ = slint::invoke_from_event_loop(bring_to_top.clone());
        } else if event.id == exit_id {
            let _ = slint::quit_event_loop();
        }
    }));

    TrayIconBuilder::new()
        .with_icon(Icon::from_resource(ICON_RESOURCE_ID, None).ok()?)
        .with_tooltip("메이플 재획용 타이머")
        .with_menu(Box::new(menu))
        .build()
        .ok()
}
