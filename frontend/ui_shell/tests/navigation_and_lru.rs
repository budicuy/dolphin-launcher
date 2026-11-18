use hyperx_domain::{ActivePopup, DialogRequest, TelemetrySample};
use hyperx_ui_shell::state::{NavigationState, QueueState};

#[test]
fn dismiss_top_layer_closes_one_layer_in_exact_priority_order() {
    let mut nav = NavigationState {
        popup: ActivePopup::AddRepo,
        manifests_drawer_open: true,
        context_menu_open: true,
        dialog_queue: vec![DialogRequest::confirm("Delete?", "Confirm")],
    };
    assert!(nav.dismiss_top_layer());
    assert!(nav.dialog_queue.is_empty());

    assert!(nav.dismiss_top_layer());
    assert!(!nav.context_menu_open);

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::RepoManager));

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::None));

    assert!(nav.dismiss_top_layer());
    assert!(!nav.manifests_drawer_open);

    assert!(!nav.dismiss_top_layer());
}

#[test]
fn telemetry_caps_at_120_samples() {
    let mut q = QueueState::default();
    for i in 0..150u64 {
        q.push_telemetry(TelemetrySample {
            net_bps: i,
            disk_bps: i * 2,
        });
    }
    assert_eq!(q.telemetry_samples().len(), 120);
    assert_eq!(q.telemetry_samples().front().unwrap().net_bps, 30);
}
