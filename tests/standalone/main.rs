//! Each case owns a private cluster. No reference installation or developer DB is used.
mod support {
    pub mod barriers;
    pub mod fencing;
    pub mod postgres;
    pub mod process;
}
use support::{
    postgres::Cluster,
    process::{Running, Site},
};

#[tokio::test]
async fn isolated_cluster_and_installed_process() {
    let db = Cluster::new().await;
    assert_eq!(db.catalog().await.len(), 3);
    let site = Site::new(&db, "inspect");
    assert!(
        site.command(&db, "--version", false)
            .args(["--help"])
            .output()
            .unwrap()
            .status
            .success()
    );
}
mod first_launch;
mod isolation;
mod recovery;
mod restart;
mod selection;

mod auth;
#[path = "../contracts/oidc_fixture.rs"]
mod oidc_fixture;
mod workspace;
mod writer_failures;
