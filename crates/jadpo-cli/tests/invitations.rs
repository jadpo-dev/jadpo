//! Joining a company by an invitation (area 9, "Joining by an
//! invitation"; chunk F3), against live PostgreSQL: the guide "Invite
//! people to a company" as it stands, with no special case for it.
//!
//! - The holder of a link joins with the role the owner chose, and as a
//!   member can't invite anyone.
//! - A code is used once: a second try is the invitation's own not-found
//!   failure, as a wrong code is.
//! - An invitation past its expiry joins no one.
//! - An owner of another company can't invite anyone into this one, and
//!   an invitation into theirs gives nothing in this one.
//!
//! The tests run through `jadpo test`. The server is the one
//! `JADPO_TEST_DATABASE_URL` names or one started from the machine's
//! PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them. `compiled.rs`
//! runs the same project compiled.

use std::fs;
use std::path::Path;

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

const GUIDE: &str = include_str!("../../../docs/guides/24-invite-people-to-a-company.md");

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

/// The guide's project, for the compiled run (`compiled.rs`).
pub(crate) fn files() -> Vec<(String, String)> {
    crate::app_packages::page_project(GUIDE, "guide-invitations")
}

#[test]
fn the_guides_invitations_join_once_before_they_expire_and_only_their_company() {
    let files = files();
    assert!(
        files
            .iter()
            .any(|(path, text)| path.ends_with(".test.jadpo") && text.contains("clock.advance")),
        "the guide tests an expired invitation"
    );
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("invitations");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in &files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    let migration = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .flatten()
        .map(|entry| fs::read_to_string(entry.path().join("postgres.sql")).unwrap_or_default())
        .collect::<String>();
    // The token's key holds across every company: redeeming finds the
    // invitation before its company is known.
    assert!(
        migration.contains(r#"ADD CONSTRAINT "company_invitation_token_key" UNIQUE ("token")"#),
        "{migration}"
    );
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("4 route tests"), "{}", tested.stdout);
}
