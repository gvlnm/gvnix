use super::*;

const CANARY: &str = "c4n4ry-s3cr3t-value";

fn env(pairs: &[(&str, &str)]) -> EnvProvider {
    EnvProvider::from_vars(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())))
}

#[test]
fn refs_parse_and_name_their_resource() {
    let r = SecretRef::parse("@cred:pg_main", Some("prod")).unwrap();
    assert_eq!(
        (r.name.as_str(), r.resource()),
        ("pg_main", "prod/pg_main".to_string())
    );
    assert_eq!(SecretRef::parse("x", None).unwrap().resource(), "x");
    assert!(SecretRef::parse("../etc/passwd", None).is_err());
    assert!(SecretRef::parse(".hidden", None).is_err());
}

#[test]
fn env_names_fields_and_profiles() {
    let p = env(&[
        ("GVNIX_CRED_PG_MAIN__PASSWORD", CANARY),
        ("GVNIX_CRED_PG_MAIN__USER", "app"),
        ("GVNIX_CRED_PROD__PG_MAIN__PASSWORD", "prod-pass"),
    ]);
    let plain = p
        .get(&SecretRef::parse("pg_main", None).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(plain.get("password").unwrap().expose_secret(), CANARY);
    assert_eq!(plain.get("user").unwrap().expose_secret(), "app");
    let prod = p
        .get(&SecretRef::parse("pg_main", Some("prod")).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(prod.get("password").unwrap().expose_secret(), "prod-pass");
    assert!(
        p.get(&SecretRef::parse("other", None).unwrap())
            .unwrap()
            .is_none()
    );
    assert_eq!(p.list().unwrap().len(), 2);
}

#[test]
fn a_secret_never_prints_its_values() {
    let p = env(&[("GVNIX_CRED_PG__PASSWORD", CANARY)]);
    let s = p
        .get(&SecretRef::parse("pg", None).unwrap())
        .unwrap()
        .unwrap();
    let shown = format!("{s:?} {:?}", s.get("password").unwrap());
    assert!(!shown.contains(CANARY), "{shown}");
    assert!(
        shown.contains("password"),
        "the field name is shown: {shown}"
    );
}

#[cfg(unix)]
fn mode(p: &std::path::Path, m: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
}

#[cfg(unix)]
fn creds() -> (tempfile::TempDir, FileProvider) {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("creds");
    std::fs::create_dir(&dir).unwrap();
    mode(&dir, 0o700);
    (d, FileProvider::new(dir))
}

#[cfg(unix)]
fn put(p: &FileProvider, file: &str, text: &str, m: u32) {
    let f = p.dir().join(file);
    std::fs::write(&f, text).unwrap();
    mode(&f, m);
}

#[cfg(unix)]
#[test]
fn files_with_a_profile_overlay() {
    let (_d, p) = creds();
    put(
        &p,
        "pg.yml",
        &format!("user: app\npassword: {CANARY}\n"),
        0o600,
    );
    put(&p, "pg.prod.yml", "password: prod-pass\n", 0o600);
    let base = p
        .get(&SecretRef::parse("pg", None).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(base.get("password").unwrap().expose_secret(), CANARY);
    let prod = p
        .get(&SecretRef::parse("pg", Some("prod")).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(prod.get("password").unwrap().expose_secret(), "prod-pass");
    assert_eq!(prod.get("user").unwrap().expose_secret(), "app");
    assert!(
        p.get(&SecretRef::parse("none", None).unwrap())
            .unwrap()
            .is_none()
    );
    let names: Vec<String> = p.list().unwrap().iter().map(SecretRef::resource).collect();
    assert_eq!(names, ["pg", "prod/pg"]);
}

#[cfg(unix)]
#[test]
fn loose_files_and_directories_are_refused_unread() {
    let (_d, p) = creds();
    put(&p, "pg.yml", &format!("password: {CANARY}\n"), 0o644);
    let e = p.get(&SecretRef::parse("pg", None).unwrap()).unwrap_err();
    assert!(e.contains("must be mode 0600 and yours"), "{e}");
    assert!(!e.contains(CANARY), "{e}");
    mode(&p.dir().join("pg.yml"), 0o600);
    mode(p.dir(), 0o755);
    let e = p.get(&SecretRef::parse("pg", None).unwrap()).unwrap_err();
    assert!(e.contains("must be mode 0700 and yours"), "{e}");
}

#[cfg(unix)]
#[test]
fn a_link_is_not_a_secret_file() {
    let (d, p) = creds();
    let target = d.path().join("elsewhere.yml");
    std::fs::write(&target, "password: x\n").unwrap();
    mode(&target, 0o600);
    std::os::unix::fs::symlink(&target, p.dir().join("pg.yml")).unwrap();
    let e = p.get(&SecretRef::parse("pg", None).unwrap()).unwrap_err();
    assert!(e.contains("must be a regular file"), "{e}");
}

#[cfg(unix)]
#[test]
fn a_bad_value_is_named_by_its_file_only() {
    let (_d, p) = creds();
    put(&p, "pg.yml", &format!("password: [{CANARY}]\n"), 0o600);
    let e = p.get(&SecretRef::parse("pg", None).unwrap()).unwrap_err();
    assert!(!e.contains(CANARY), "{e}");
}

#[test]
fn the_chain_takes_the_first_hit() {
    let chain: Vec<Box<dyn SecretProvider>> = vec![
        Box::new(env(&[("GVNIX_CRED_PG__PASSWORD", "from-env")])),
        Box::new(FileProvider::new(std::path::PathBuf::from(
            "/nonexistent/creds",
        ))),
    ];
    let s = resolve(&chain, &SecretRef::parse("pg", None).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(s.get("password").unwrap().expose_secret(), "from-env");
    assert!(
        resolve(&chain, &SecretRef::parse("x", None).unwrap())
            .unwrap()
            .is_none()
    );
}

#[test]
fn inline_uri_secrets_are_found_and_redacted() {
    assert_eq!(
        inline_secret(&format!(
            "postgres://app:{CANARY}@db:5432/x?sslmode=require"
        ))
        .as_deref(),
        Some("postgres://app:***@db:5432/x?sslmode=require")
    );
    assert_eq!(inline_secret("postgres://app@db/x"), None, "no password");
    assert_eq!(inline_secret("file:out.jsonl"), None);
    assert_eq!(
        inline_secret("s3://bucket/k:ey@x"),
        None,
        "the path is not userinfo"
    );
}

/// api-0.119: `hosts` in a file (a list) or the environment (text) binds a secret; it is
/// not a field afterwards.
#[test]
fn host_binding() {
    let env = EnvProvider::from_vars([
        ("GVNIX_CRED_API__TOKEN".to_string(), "t0k".to_string()),
        (
            "GVNIX_CRED_API__HOSTS".to_string(),
            "api.example.com, *.corp.example".to_string(),
        ),
    ]);
    let chain: Vec<Box<dyn SecretProvider>> = vec![Box::new(env)];
    let s = resolve(&chain, &SecretRef::parse("@cred:api", None).unwrap())
        .unwrap()
        .unwrap();
    assert!(s.get("hosts").is_none());
    for (h, ok) in [
        ("api.example.com", true),
        ("API.Example.COM.", true),
        ("x.corp.example", true),
        ("a.b.corp.example", true),
        ("corp.example", false),
        ("xcorp.example", false),
        ("evil.example", false),
        ("api.example.com.evil", false),
    ] {
        assert_eq!(s.allows_host(h), ok, "{h}");
    }
    assert!(Secret::default().allows_host("anything"));

    let d = tempfile::tempdir().unwrap();
    let creds = d.path().join("creds");
    std::fs::create_dir(&creds).unwrap();
    let f = creds.join("gh.yml");
    std::fs::write(
        &f,
        "user: me\npassword: pw\nhosts: [api.github.com, \"[::1]\"]\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        let chain: Vec<Box<dyn SecretProvider>> = vec![Box::new(FileProvider::new(creds))];
        let s = resolve(&chain, &SecretRef::parse("gh", None).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(s.fields.keys().collect::<Vec<_>>(), ["password", "user"]);
        assert!(s.allows_host("api.github.com") && s.allows_host("::1"));
        assert!(!s.allows_host("github.com"));
    }
}
