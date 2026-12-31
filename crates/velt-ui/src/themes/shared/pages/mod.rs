//! Fluent page dispatcher.

#[cfg(feature = "theme-fluent")]
use crate::VeltUi;
#[cfg(feature = "theme-fluent")]
use crate::painter::Rect;
#[cfg(feature = "theme-fluent")]
use velt_state::AppState;

pub(crate) mod memory;
pub(crate) mod performance;
pub(crate) mod ports;
#[cfg(feature = "theme-fluent")]
pub(crate) mod processes;
pub(crate) mod services;
#[cfg(feature = "theme-fluent")]
pub(crate) mod settings;
pub(crate) mod startup;
pub(crate) mod users;

#[cfg(feature = "theme-fluent")]
pub(crate) fn draw(
    ui: &mut VeltUi,
    state: &AppState,
    area: Rect,
    proc_items: &[velt_state::ProcessListItem],
) {
    let Some(area) = ui.data_viewport(state, area) else {
        return;
    };
    match ui.active_tab {
        crate::ActiveTab::Processes => processes::draw(ui, state, area, proc_items),
        crate::ActiveTab::Performance => performance::draw(ui, state, area),
        crate::ActiveTab::Startup => startup::draw(ui, area),
        crate::ActiveTab::Users => users::draw(ui, state, area),
        crate::ActiveTab::Services => services::draw(ui, state, area),
        crate::ActiveTab::Hunter => ports::draw(ui, state, area),
        crate::ActiveTab::MemoryCleaner => memory::draw(ui, area),
        crate::ActiveTab::Settings => settings::draw(ui, state, area),
        #[cfg(feature = "plus")]
        crate::ActiveTab::Kernel => crate::plus::pages::draw_kernel(ui, state, area),
    }
}
