//! Made-up tile and widget, and taps on them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use heimdall_types::{Glance, Shortcuts, WidgetKind};
use leptos::prelude::*;

use super::{FOREVER, scene, sleep};
use crate::bridge;
use heimdall_view::shortcuts::SETS;

/// By then the scene has compared the saves, and the return to the app is in the past.
const LATER: std::time::Duration = std::time::Duration::from_secs(6);

thread_local! {
    static HANDLER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static TAPPED: Cell<Option<bool>> = const { Cell::new(None) };
    static ADDED: Cell<bool> = const { Cell::new(false) };
    static WIDGETS: RefCell<Vec<WidgetKind>> = const { RefCell::new(Vec::new()) };
}

/// Leaves it on the page, for whoever inspects the scene.
pub fn show_glance(glance: &Glance) {
    if let Some(root) = bridge::root() {
        root.set_attribute("data-glance", &format!("{glance:?}"))
            .expect("valid name");
    }
}

pub async fn shortcuts() -> Option<Shortcuts> {
    sleep(60).await;
    match scene().as_str() {
        "shortcuts-loading" => sleep(FOREVER).await,
        "shortcuts-unknown" | "shortcuts-by-hand" => return Some(Shortcuts::default()),
        _ => {}
    }
    let all = scene() == "shortcuts-added";
    let added = match scene().as_str() {
        "shortcuts-added" => SETS.iter().flat_map(|set| set.kinds).copied().collect(),
        "shortcuts-some" => vec![WidgetKind::Adaptive, WidgetKind::Game],
        _ => WIDGETS.with_borrow(Clone::clone),
    };
    Some(Shortcuts {
        tile: Some(all || ADDED.get()),
        widget: Some(!added.is_empty()),
        added,
    })
}

pub async fn add_widget(kind: WidgetKind) -> Result<bool, String> {
    match scene().as_str() {
        "shortcuts-widget-asking" => sleep(FOREVER).await,
        "shortcuts-widget-refused" => return Ok(false),
        "shortcuts-widget-by-hand" => {
            return Err("A tela inicial não aceitou o pedido. Toque e segure nela, abra a lista de widgets e escolha o Heimdall.".into());
        }
        _ => sleep(400).await,
    }
    WIDGETS.with_borrow_mut(|widgets| widgets.push(kind));
    Ok(true)
}

pub async fn add_shortcut() -> Result<bool, String> {
    match scene().as_str() {
        "shortcuts-asking" => sleep(FOREVER).await,
        "shortcuts-refused" => return Ok(false),
        "shortcuts-by-hand" => {
            return Err("Neste celular, o botão entra à mão: abra as Configurações rápidas, toque em editar e arraste o Heimdall para os botões ativos.".into());
        }
        _ => sleep(400).await,
    }
    ADDED.set(true);
    Ok(true)
}

pub fn on_shortcut(handler: impl Fn() + 'static) {
    HANDLER.set(Some(Rc::new(handler)));
}

/// The scenes that are opened by a shortcut answer yes at first.
pub fn take_shortcut() -> bool {
    let opened = matches!(scene().as_str(), "sync-shortcut" | "sync-shortcut-conflict");
    let tapped = TAPPED.get().unwrap_or(opened);
    TAPPED.set(Some(false));
    tapped
}

pub fn tap_later() {
    set_timeout(
        || {
            TAPPED.set(Some(true));
            if let Some(handler) = HANDLER.with_borrow(Clone::clone) {
                handler();
            }
        },
        LATER,
    );
}
