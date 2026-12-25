//! Read the active workspace. Never request activation or inspect other windows.
use anyhow::{Result, ensure};
use c::wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::State;
use c::{
    sctk,
    wayland_client::{
        Connection, QueueHandle, globals::registry_queue_init, protocol::wl_output::WlOutput,
    },
    workspace::{WorkspaceHandler, WorkspaceState},
};
use cosmic_client_toolkit as c;
use sctk::{
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
};
struct App {
    reg: RegistryState,
    out: OutputState,
    ws: WorkspaceState,
    last: Option<usize>,
}
impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.reg
    }
    sctk::registry_handlers!(OutputState);
}
impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.out
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}
impl WorkspaceHandler for App {
    fn workspace_state(&mut self) -> &mut WorkspaceState {
        &mut self.ws
    }
    fn done(&mut self) {
        let groups: Vec<_> = self.ws.workspace_groups().collect();
        let mut active = 0;
        if let [group] = groups.as_slice()
            && group.outputs.len() == 1
        {
            let mut list: Vec<_> = self
                .ws
                .workspaces()
                .filter(|w| group.workspaces.contains(&w.handle))
                .collect();
            list.sort_by_key(|w| &w.coordinates);
            if !list
                .windows(2)
                .any(|pair| pair[0].coordinates == pair[1].coordinates)
                && list
                    .iter()
                    .filter(|w| w.state.contains(State::Active))
                    .count()
                    == 1
                && let Some(i) = list.iter().position(|w| w.state.contains(State::Active))
            {
                active = i + 1;
            }
        }
        if self.last != Some(active) {
            println!("{active}");
            self.last = Some(active);
        }
    }
}
sctk::delegate_registry!(App);
sctk::delegate_output!(App);
c::delegate_workspace!(App);
fn main() -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let q = queue.handle();
    let reg = RegistryState::new(&globals);
    let mut app = App {
        out: OutputState::new(&globals, &q),
        ws: WorkspaceState::new(&reg, &q),
        reg,
        last: None,
    };
    let follow = std::env::args().nth(1);
    ensure!(
        matches!(follow.as_deref(), None | Some("--follow")),
        "expected --follow"
    );
    for _ in 0..5 {
        queue.roundtrip(&mut app)?;
        if app.last.is_some() {
            break;
        }
    }
    ensure!(app.last.is_some(), "no workspace events");
    while follow.is_some() {
        queue.blocking_dispatch(&mut app)?;
    }
    Ok(())
}
