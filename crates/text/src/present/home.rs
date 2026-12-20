use openremote_proto::ui;

pub(super) fn layout(state: &ui::AppState) -> ui::HomeLayout {
    if state.problem.is_some() {
        ui::HomeLayout::Problem
    } else if !state.machines.is_empty() {
        ui::HomeLayout::Grid
    } else if state.pairing.is_some() {
        ui::HomeLayout::Pairing
    } else {
        ui::HomeLayout::Empty
    }
}
