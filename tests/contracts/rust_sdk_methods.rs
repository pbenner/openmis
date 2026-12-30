//! Compile every catalog method; declarations alone cannot satisfy this test.
pub fn names() -> Vec<&'static str> {
    vec![
        "apply_model_preview",
        "cancel_operation",
        "cancel_transfer",
        "change_entity_lifecycle",
        "check_schema_proposal_review",
        "complete_session",
        "copy_entity_file",
        "create_compatibility_assessment",
        "create_directory",
        "create_entity",
        "create_grant",
        "create_group",
        "create_handover",
        "create_identity",
        "create_membership",
        "create_process",
        "create_relation",
        "create_schema_proposal",
        "create_session",
        "create_snapshot",
        "create_transfer",
        "delete_entity",
        "delete_grant",
        "delete_group",
        "delete_identity",
        "delete_membership",
        "delete_relation",
        "delete_session",
        "delete_snapshot",
        "download_dataset_file",
        "download_entity_file",
        "export_model_bundle",
        "export_schema_review_package",
        "finalize_transfer",
        "get_capabilities",
        "get_compatibility",
        "get_entity",
        "get_entity_file",
        "get_entity_type",
        "get_group",
        "get_handover",
        "get_health",
        "get_identity",
        "get_model",
        "get_model_preview",
        "get_operation",
        "get_process",
        "get_process_revision",
        "get_property_definition",
        "get_schema_proposal",
        "get_schema_release",
        "get_session",
        "get_snapshot",
        "get_transfer",
        "get_vocabulary",
        "list_auth_providers",
        "list_dataset_files",
        "list_entities",
        "list_entity_files",
        "list_entity_types",
        "list_grants",
        "list_groups",
        "list_history",
        "list_identities",
        "list_memberships",
        "list_model_applications",
        "list_models",
        "list_operations",
        "list_processes",
        "list_property_definitions",
        "list_relations",
        "list_roles",
        "list_schema_catalog",
        "list_schema_proposals",
        "list_snapshot_entries",
        "list_snapshots",
        "list_transfer_chunks",
        "list_vocabularies",
        "list_vocabulary_terms",
        "move_entity_file",
        "preview_model",
        "publish_process",
        "purge_entity_file",
        "put_transfer_chunk",
        "refresh_session",
        "restore_entity",
        "restore_entity_file",
        "search_entities",
        "trash_entity_file",
        "update_entity",
        "update_entity_file",
        "update_group",
        "update_handover",
        "update_identity",
        "update_process",
        "update_schema_proposal",
    ]
}
pub fn assert_async() {
    let _ = openmis_client::Client::apply_model_preview;
    let _ = openmis_client::Client::cancel_operation;
    let _ = openmis_client::Client::cancel_transfer;
    let _ = openmis_client::Client::change_entity_lifecycle;
    let _ = openmis_client::Client::check_schema_proposal_review;
    let _ = openmis_client::Client::complete_session;
    let _ = openmis_client::Client::copy_entity_file;
    let _ = openmis_client::Client::create_compatibility_assessment;
    let _ = openmis_client::Client::create_directory;
    let _ = openmis_client::Client::create_entity;
    let _ = openmis_client::Client::create_grant;
    let _ = openmis_client::Client::create_group;
    let _ = openmis_client::Client::create_handover;
    let _ = openmis_client::Client::create_identity;
    let _ = openmis_client::Client::create_membership;
    let _ = openmis_client::Client::create_process;
    let _ = openmis_client::Client::create_relation;
    let _ = openmis_client::Client::create_schema_proposal;
    let _ = openmis_client::Client::create_session;
    let _ = openmis_client::Client::create_snapshot;
    let _ = openmis_client::Client::create_transfer;
    let _ = openmis_client::Client::delete_entity;
    let _ = openmis_client::Client::delete_grant;
    let _ = openmis_client::Client::delete_group;
    let _ = openmis_client::Client::delete_identity;
    let _ = openmis_client::Client::delete_membership;
    let _ = openmis_client::Client::delete_relation;
    let _ = openmis_client::Client::delete_session;
    let _ = openmis_client::Client::delete_snapshot;
    let _ = openmis_client::Client::download_dataset_file;
    let _ = openmis_client::Client::download_entity_file;
    let _ = openmis_client::Client::export_model_bundle;
    let _ = openmis_client::Client::export_schema_review_package;
    let _ = openmis_client::Client::finalize_transfer;
    let _ = openmis_client::Client::get_capabilities;
    let _ = openmis_client::Client::get_compatibility;
    let _ = openmis_client::Client::get_entity;
    let _ = openmis_client::Client::get_entity_file;
    let _ = openmis_client::Client::get_entity_type;
    let _ = openmis_client::Client::get_group;
    let _ = openmis_client::Client::get_handover;
    let _ = openmis_client::Client::get_health;
    let _ = openmis_client::Client::get_identity;
    let _ = openmis_client::Client::get_model;
    let _ = openmis_client::Client::get_model_preview;
    let _ = openmis_client::Client::get_operation;
    let _ = openmis_client::Client::get_process;
    let _ = openmis_client::Client::get_process_revision;
    let _ = openmis_client::Client::get_property_definition;
    let _ = openmis_client::Client::get_schema_proposal;
    let _ = openmis_client::Client::get_schema_release;
    let _ = openmis_client::Client::get_session;
    let _ = openmis_client::Client::get_snapshot;
    let _ = openmis_client::Client::get_transfer;
    let _ = openmis_client::Client::get_vocabulary;
    let _ = openmis_client::Client::list_auth_providers;
    let _ = openmis_client::Client::list_dataset_files;
    let _ = openmis_client::Client::list_entities;
    let _ = openmis_client::Client::list_entity_files;
    let _ = openmis_client::Client::list_entity_types;
    let _ = openmis_client::Client::list_grants;
    let _ = openmis_client::Client::list_groups;
    let _ = openmis_client::Client::list_history;
    let _ = openmis_client::Client::list_identities;
    let _ = openmis_client::Client::list_memberships;
    let _ = openmis_client::Client::list_model_applications;
    let _ = openmis_client::Client::list_models;
    let _ = openmis_client::Client::list_operations;
    let _ = openmis_client::Client::list_processes;
    let _ = openmis_client::Client::list_property_definitions;
    let _ = openmis_client::Client::list_relations;
    let _ = openmis_client::Client::list_roles;
    let _ = openmis_client::Client::list_schema_catalog;
    let _ = openmis_client::Client::list_schema_proposals;
    let _ = openmis_client::Client::list_snapshot_entries;
    let _ = openmis_client::Client::list_snapshots;
    let _ = openmis_client::Client::list_transfer_chunks;
    let _ = openmis_client::Client::list_vocabularies;
    let _ = openmis_client::Client::list_vocabulary_terms;
    let _ = openmis_client::Client::move_entity_file;
    let _ = openmis_client::Client::preview_model;
    let _ = openmis_client::Client::publish_process;
    let _ = openmis_client::Client::purge_entity_file;
    let _ = openmis_client::Client::put_transfer_chunk;
    let _ = openmis_client::Client::refresh_session;
    let _ = openmis_client::Client::restore_entity;
    let _ = openmis_client::Client::restore_entity_file;
    let _ = openmis_client::Client::search_entities;
    let _ = openmis_client::Client::trash_entity_file;
    let _ = openmis_client::Client::update_entity;
    let _ = openmis_client::Client::update_entity_file;
    let _ = openmis_client::Client::update_group;
    let _ = openmis_client::Client::update_handover;
    let _ = openmis_client::Client::update_identity;
    let _ = openmis_client::Client::update_process;
    let _ = openmis_client::Client::update_schema_proposal;
}
#[cfg(feature = "blocking")]
pub fn assert_blocking() {
    let _ = openmis_client::blocking::Client::apply_model_preview;
    let _ = openmis_client::blocking::Client::cancel_operation;
    let _ = openmis_client::blocking::Client::cancel_transfer;
    let _ = openmis_client::blocking::Client::change_entity_lifecycle;
    let _ = openmis_client::blocking::Client::check_schema_proposal_review;
    let _ = openmis_client::blocking::Client::complete_session;
    let _ = openmis_client::blocking::Client::copy_entity_file;
    let _ = openmis_client::blocking::Client::create_compatibility_assessment;
    let _ = openmis_client::blocking::Client::create_directory;
    let _ = openmis_client::blocking::Client::create_entity;
    let _ = openmis_client::blocking::Client::create_grant;
    let _ = openmis_client::blocking::Client::create_group;
    let _ = openmis_client::blocking::Client::create_handover;
    let _ = openmis_client::blocking::Client::create_identity;
    let _ = openmis_client::blocking::Client::create_membership;
    let _ = openmis_client::blocking::Client::create_process;
    let _ = openmis_client::blocking::Client::create_relation;
    let _ = openmis_client::blocking::Client::create_schema_proposal;
    let _ = openmis_client::blocking::Client::create_session;
    let _ = openmis_client::blocking::Client::create_snapshot;
    let _ = openmis_client::blocking::Client::create_transfer;
    let _ = openmis_client::blocking::Client::delete_entity;
    let _ = openmis_client::blocking::Client::delete_grant;
    let _ = openmis_client::blocking::Client::delete_group;
    let _ = openmis_client::blocking::Client::delete_identity;
    let _ = openmis_client::blocking::Client::delete_membership;
    let _ = openmis_client::blocking::Client::delete_relation;
    let _ = openmis_client::blocking::Client::delete_session;
    let _ = openmis_client::blocking::Client::delete_snapshot;
    let _ = openmis_client::blocking::Client::download_dataset_file;
    let _ = openmis_client::blocking::Client::download_entity_file;
    let _ = openmis_client::blocking::Client::export_model_bundle;
    let _ = openmis_client::blocking::Client::export_schema_review_package;
    let _ = openmis_client::blocking::Client::finalize_transfer;
    let _ = openmis_client::blocking::Client::get_capabilities;
    let _ = openmis_client::blocking::Client::get_compatibility;
    let _ = openmis_client::blocking::Client::get_entity;
    let _ = openmis_client::blocking::Client::get_entity_file;
    let _ = openmis_client::blocking::Client::get_entity_type;
    let _ = openmis_client::blocking::Client::get_group;
    let _ = openmis_client::blocking::Client::get_handover;
    let _ = openmis_client::blocking::Client::get_health;
    let _ = openmis_client::blocking::Client::get_identity;
    let _ = openmis_client::blocking::Client::get_model;
    let _ = openmis_client::blocking::Client::get_model_preview;
    let _ = openmis_client::blocking::Client::get_operation;
    let _ = openmis_client::blocking::Client::get_process;
    let _ = openmis_client::blocking::Client::get_process_revision;
    let _ = openmis_client::blocking::Client::get_property_definition;
    let _ = openmis_client::blocking::Client::get_schema_proposal;
    let _ = openmis_client::blocking::Client::get_schema_release;
    let _ = openmis_client::blocking::Client::get_session;
    let _ = openmis_client::blocking::Client::get_snapshot;
    let _ = openmis_client::blocking::Client::get_transfer;
    let _ = openmis_client::blocking::Client::get_vocabulary;
    let _ = openmis_client::blocking::Client::list_auth_providers;
    let _ = openmis_client::blocking::Client::list_dataset_files;
    let _ = openmis_client::blocking::Client::list_entities;
    let _ = openmis_client::blocking::Client::list_entity_files;
    let _ = openmis_client::blocking::Client::list_entity_types;
    let _ = openmis_client::blocking::Client::list_grants;
    let _ = openmis_client::blocking::Client::list_groups;
    let _ = openmis_client::blocking::Client::list_history;
    let _ = openmis_client::blocking::Client::list_identities;
    let _ = openmis_client::blocking::Client::list_memberships;
    let _ = openmis_client::blocking::Client::list_model_applications;
    let _ = openmis_client::blocking::Client::list_models;
    let _ = openmis_client::blocking::Client::list_operations;
    let _ = openmis_client::blocking::Client::list_processes;
    let _ = openmis_client::blocking::Client::list_property_definitions;
    let _ = openmis_client::blocking::Client::list_relations;
    let _ = openmis_client::blocking::Client::list_roles;
    let _ = openmis_client::blocking::Client::list_schema_catalog;
    let _ = openmis_client::blocking::Client::list_schema_proposals;
    let _ = openmis_client::blocking::Client::list_snapshot_entries;
    let _ = openmis_client::blocking::Client::list_snapshots;
    let _ = openmis_client::blocking::Client::list_transfer_chunks;
    let _ = openmis_client::blocking::Client::list_vocabularies;
    let _ = openmis_client::blocking::Client::list_vocabulary_terms;
    let _ = openmis_client::blocking::Client::move_entity_file;
    let _ = openmis_client::blocking::Client::preview_model;
    let _ = openmis_client::blocking::Client::publish_process;
    let _ = openmis_client::blocking::Client::purge_entity_file;
    let _ = openmis_client::blocking::Client::put_transfer_chunk;
    let _ = openmis_client::blocking::Client::refresh_session;
    let _ = openmis_client::blocking::Client::restore_entity;
    let _ = openmis_client::blocking::Client::restore_entity_file;
    let _ = openmis_client::blocking::Client::search_entities;
    let _ = openmis_client::blocking::Client::trash_entity_file;
    let _ = openmis_client::blocking::Client::update_entity;
    let _ = openmis_client::blocking::Client::update_entity_file;
    let _ = openmis_client::blocking::Client::update_group;
    let _ = openmis_client::blocking::Client::update_handover;
    let _ = openmis_client::blocking::Client::update_identity;
    let _ = openmis_client::blocking::Client::update_process;
    let _ = openmis_client::blocking::Client::update_schema_proposal;
}
