use sqlx::{Connection, PgConnection};
use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub struct Cluster {
    pub root: PathBuf,
    bin: PathBuf,
}
impl Cluster {
    pub async fn new() -> Self {
        Self::with_capacity(80).await
    }
    pub async fn with_capacity(capacity: u16) -> Self {
        let bin = PathBuf::from(
            std::env::var_os("PG18_TEST_BIN")
                .expect("set PG18_TEST_BIN to PostgreSQL 18 bin directory"),
        );
        assert!(bin.is_absolute());
        let root = std::env::temp_dir().join(format!(
            "ompg-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let db = Self { bin, root };
        let data = db.root.join("data");
        let out = Command::new(db.bin.join("initdb"))
            .args([
                "-U",
                "fixture",
                "--no-sync",
                "--auth-local=trust",
                "--auth-host=reject",
                "--locale=C",
                "-E",
                "UTF8",
                "-D",
            ])
            .arg(&data)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            fs::read_to_string(data.join("PG_VERSION")).unwrap().trim(),
            "18"
        );
        let socket = db.root.to_str().unwrap().replace('\'', "''");
        fs::write(data.join("postgresql.auto.conf"), format!("listen_addresses = ''\nunix_socket_directories = '{socket}'\nmax_prepared_transactions = {capacity}\nfsync = off\n")).unwrap();
        let out = Command::new(db.bin.join("pg_ctl"))
            .arg("-D")
            .arg(&data)
            .args(["-w", "-l"])
            .arg(db.root.join("pg.log"))
            .arg("start")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{:?} {:?}",
            out,
            fs::read_to_string(db.root.join("pg.log"))
        );
        let mut c = db.admin("postgres").await;
        sqlx::raw_sql("CREATE ROLE om_setup LOGIN CREATEDB;
 GRANT CREATE ON DATABASE postgres TO om_setup;
 CREATE ROLE om_control_owner LOGIN; CREATE ROLE om_research_owner LOGIN;
 GRANT om_control_owner,om_research_owner TO om_setup WITH INHERIT FALSE;
 CREATE ROLE om_control LOGIN; CREATE ROLE om_reader LOGIN; CREATE ROLE om_writer LOGIN;
 GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO om_setup,om_control_owner,om_research_owner,om_control,om_reader,om_writer;").execute(&mut c).await.unwrap();
        db
    }
    pub fn url(&self, role: &str, database: &str) -> String {
        let mut u = url::Url::parse(&format!(
            "postgresql://{role}:test-private@localhost/{database}"
        ))
        .unwrap();
        u.query_pairs_mut()
            .append_pair("host", self.root.to_str().unwrap())
            .append_pair("sslmode", "disable");
        u.to_string()
    }
    pub async fn admin(&self, name: &str) -> PgConnection {
        PgConnection::connect(&self.url("fixture", name))
            .await
            .unwrap()
    }
    pub async fn catalog(&self) -> Vec<(String, i64, String)> {
        sqlx::query_as("SELECT datname::text, oid::bigint,pg_get_userbyid(datdba)::text FROM pg_database ORDER BY 1").fetch_all(&mut self.admin("postgres").await).await.unwrap()
    }
}
impl Drop for Cluster {
    fn drop(&mut self) {
        let data = self.root.join("data");
        if data.join("postmaster.pid").exists()
            && !Command::new(self.bin.join("pg_ctl"))
                .arg("-D")
                .arg(&data)
                .args(["-m", "immediate", "-w", "stop"])
                .output()
                .is_ok_and(|r| r.status.success())
        {
            return;
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}
