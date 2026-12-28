//! Shared assertions for real coordinator history effects, publication and replay.
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    history::HistoryReader,
    records::{ReadSettings, RecordKind},
};
use openmis_coordination::publication::Publication;
use serde_json::Value;
use sqlx::PgPool;
use std::time::Duration;

pub fn reader(pool: &PgPool, p: &Publication) -> HistoryReader<Publication> {
    HistoryReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        p.clone(),
        ReadSettings {
            max_page_size: 256,
            max_scan: 65536,
            max_native_bytes: 67_108_864,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap()
}
pub async fn stored(pool: &PgPool, kind: RecordKind, id: &str) -> Vec<Value> {
    let (native, column, sources): (&str, &str, Vec<(&str, &str)>) = match kind {
        RecordKind::Spaces => return vec![],
        RecordKind::Projects => (
            "projects",
            "perm_id",
            vec![("project_relationships_history", "main_proj_id")],
        ),
        RecordKind::Collections => (
            "experiments_all",
            "perm_id",
            vec![
                ("experiment_properties_history", "expe_id"),
                ("experiment_relationships_history", "main_expe_id"),
            ],
        ),
        RecordKind::Objects => (
            "samples_all",
            "perm_id",
            vec![
                ("sample_properties_history", "samp_id"),
                ("sample_relationships_history", "main_samp_id"),
            ],
        ),
        RecordKind::Datasets => (
            "data_all",
            "code",
            vec![
                ("data_set_properties_history", "ds_id"),
                ("data_set_relationships_history", "main_data_id"),
                ("data_set_copies_history", "data_id"),
            ],
        ),
    };
    let mut result = Vec::new();
    for (table, owner) in sources {
        let rows:Vec<Value>=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT jsonb_build_object('table','{table}','row',to_jsonb(h)) FROM {table} h WHERE {owner}=(SELECT id FROM {native} WHERE {column}=$1) ORDER BY h.id"))).bind(id).fetch_all(pool).await.unwrap();
        result.extend(rows);
    }
    result
}
