//! The installed executable has no test switches. Exit a separate process at a
//! recorded database boundary and retry using the ordinary installed executable.
use super::postgres::Cluster;
use openmis_coordination::{
    bootstrap::{Setup, Targets},
    control::DatabaseConfig,
};
use std::process::Command;

pub async fn crash_child() {
    let url = |name: &str| std::env::var(name).unwrap();
    let targets = Targets {
        reader: url("READER").parse().unwrap(),
        control: DatabaseConfig::new(url("CONTROL"), "om_control".into(), "om_control".into(), 2)
            .unwrap(),
    };
    let setup = Setup {
        enrollment: None,
        maintenance: url("MAINT").parse().unwrap(),
        research_owner: Some(url("OWNER").parse().unwrap()),
        control_owner: Some(
            DatabaseConfig::new(
                url("CONTROL_OWNER"),
                "om_control".into(),
                "om_control_owner".into(),
                1,
            )
            .unwrap(),
        ),
    };
    let phase = url("INTERRUPT_PHASE");
    let run=targets
        .create_observed(setup, |point| {
            if phase == point {std::process::exit(86)}
            let sql=match (phase.as_str(),point){
             ("lock_loss","control_marked")=>"SELECT pg_terminate_backend(pid,5000) FROM pg_stat_activity WHERE usename='om_setup' AND datname='postgres'",
             ("duplicate","creating_control")=>"CREATE DATABASE om_control",
             _=>return,
            };
            assert!(Command::new(url("PSQL")).args(["-X","-v","ON_ERROR_STOP=1","-h",&url("SOCKET"),"-U","fixture","-d","postgres","-c",sql]).status().unwrap().success());
        })
        .await;
    if matches!(phase.as_str(), "lock_loss" | "duplicate") && run.is_err() {
        std::process::exit(86)
    }
    panic!("phase was not reached");
}
pub fn interrupt(db: &Cluster, step: &str) {
    let result = Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .args(["--exact", "recovery::interrupted_setup"])
        .env("INTERRUPT_PHASE", step)
        .env(
            "PSQL",
            std::path::PathBuf::from(std::env::var_os("PG18_TEST_BIN").unwrap()).join("psql"),
        )
        .env("SOCKET", &db.root)
        .env("READER", db.url("om_reader", "om_data"))
        .env("CONTROL", db.url("om_control", "om_control"))
        .env("MAINT", db.url("om_setup", "postgres"))
        .env("OWNER", db.url("om_research_owner", "om_data"))
        .env("CONTROL_OWNER", db.url("om_control_owner", "om_control"))
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(86), "{step}: {result:?}");
}
