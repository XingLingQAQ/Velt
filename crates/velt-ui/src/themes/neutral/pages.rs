//! Neutral page dispatcher: Neutral Processes / Performance / Settings plus
//! the Fluent-hosted management pages restyled through the neutral palette.

use crate::painter::Rect;
use crate::themes::shared::pages;
use crate::{ActiveTab, VeltUi};
use velt_state::AppState;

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
        ActiveTab::Processes => super::processes::draw(ui, state, area, proc_items),
        ActiveTab::Performance => super::performance::draw(ui, state, area),
        ActiveTab::Startup => pages::startup::draw(ui, area),
        ActiveTab::Users => pages::users::draw(ui, state, area),
        ActiveTab::Services => pages::services::draw(ui, state, area),
        ActiveTab::Hunter => pages::ports::draw(ui, state, area),
        ActiveTab::MemoryCleaner => pages::memory::draw(ui, area),
        ActiveTab::Settings => super::settings::draw(ui, state, area),
        #[cfg(feature = "plus")]
        ActiveTab::Kernel => crate::plus::pages::draw_kernel(ui, state, area),
    }
}
