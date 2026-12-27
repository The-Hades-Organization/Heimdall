//! Draws the icons.

pub use heimdall_view::icons::Icon;
use leptos::prelude::*;

pub fn draw(icon: Icon) -> impl IntoView {
    view! {
        <svg class="icon" aria-hidden="true" viewBox="0 -960 960 960">
            <path d=icon.path()></path>
        </svg>
    }
}
