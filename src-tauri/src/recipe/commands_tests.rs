use super::*;
use crate::recipe::encode::tests::saved_recipe;
use crate::recipe::transfer::Handshake;

fn ready_status(recipe: &Recipe) -> TransferStatus {
    TransferStatus {
        handshake: Some(Handshake {
            pc_cmd: 0,
            plc_ack: 0,
            plc_idle: 1,
            act_sku: recipe.summary.sku.clone(),
            act_rev: recipe.summary.recipe_rev,
        }),
        busy: false,
        needs_reconcile: false,
        // Matching recipes do not need permission to write; mismatches still go through apply.
        commissioned: false,
        max_write_words: None,
        confirmation_reference: String::new(),
        blocked_reason: Some("Not commissioned".into()),
        read_error: None,
    }
}

#[test]
fn matching_recipe_can_be_confirmed_without_transfer_commissioning() {
    let recipe = saved_recipe();
    let status = ready_status(&recipe);
    assert_eq!(
        selection_mode(&recipe).unwrap(),
        Mode::Recipe {
            revision: Some(recipe.summary.recipe_rev),
        },
    );
    assert!(verify_handshake(&status).is_ok());
    assert!(matches_recipe(&status, &recipe));
}

#[test]
fn either_mismatched_identity_field_requires_recipe_transfer() {
    let recipe = saved_recipe();
    let mut status = ready_status(&recipe);
    status.handshake.as_mut().unwrap().act_sku = "OTHER-SKU".into();
    assert!(verify_handshake(&status).is_ok());
    assert!(!matches_recipe(&status, &recipe));
    status = ready_status(&recipe);
    status.handshake.as_mut().unwrap().act_rev -= 1;
    assert!(verify_handshake(&status).is_ok());
    assert!(!matches_recipe(&status, &recipe));
}

#[test]
fn unconfigured_recipe_uses_existing_plc_but_invalid_saved_recipe_never_does() {
    let mut recipe = saved_recipe();
    recipe.summary.configured = false;
    recipe.summary.recipe_rev = 0;
    recipe.stations.butt.enabled = None;
    assert_eq!(selection_mode(&recipe).unwrap(), Mode::ExistingPlc);

    recipe.summary.configured = true;
    recipe.summary.recipe_rev = 1;
    assert!(selection_mode(&recipe).is_err());
    recipe = saved_recipe();
    recipe.stations.butt.num_points = Some(5);
    assert!(selection_mode(&recipe).is_err());
}

#[test]
fn stopped_machine_and_complete_handshake_are_required_even_when_identity_matches() {
    let recipe = saved_recipe();
    for field in ["idle", "command", "ack", "busy", "pending", "read", "missing"] {
        let mut status = ready_status(&recipe);
        match field {
            "idle" => status.handshake.as_mut().unwrap().plc_idle = 0,
            "command" => status.handshake.as_mut().unwrap().pc_cmd = 1,
            "ack" => status.handshake.as_mut().unwrap().plc_ack = 1,
            "busy" => status.busy = true,
            "pending" => status.needs_reconcile = true,
            "read" => status.read_error = Some("Disconnected".into()),
            "missing" => status.handshake = None,
            _ => unreachable!(),
        }
        assert!(verify_handshake(&status).is_err(), "{field}");
        assert!(!matches_recipe(&status, &recipe), "{field}");
    }
}
