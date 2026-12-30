use base64::{Engine as _, engine::general_purpose::STANDARD};
use folio_core::model::{Attr, Block, DiagnosticCode, Document, Inline};
use folio_core::resource::{
    ConversionContext, RemoteReference, ResolvedResource, ResourceOptions, ResourceQuotas,
    validate_media_name,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct TempTree(PathBuf);
impl TempTree {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "folioforge-resource-{}-{nonce}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn context(root: &Path, quotas: ResourceQuotas) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: root.to_owned(),
        allowed_roots: vec![root.to_owned()],
        search_paths: vec![],
        quotas,
        source: Some("input.md".into()),
    })
    .unwrap()
}
fn quotas() -> ResourceQuotas {
    ResourceQuotas {
        max_input_bytes: 1024,
        max_resource_bytes: 1024,
        max_total_bytes: 4096,
        max_resources: 8,
        max_nodes: 17,
        max_depth: 7,
        max_elapsed: Duration::from_secs(3),
    }
}

#[test]
fn local_resources_decode_url_paths_and_reuse_bytes() {
    let tree = TempTree::new();
    fs::write(tree.path().join("café image #1.png"), b"same bytes").unwrap();
    let mut ctx = context(tree.path(), quotas());
    assert_eq!(ctx.validation_limits().max_nodes, 17);
    assert_eq!(ctx.validation_limits().max_depth, 7);
    let first = ctx
        .resolve_page_reference("caf%C3%A9%20image%20%231.png#page%201")
        .unwrap();
    let ResolvedResource::Embedded { asset, .. } = first else {
        panic!("unexpected {first:?}");
    };
    assert_eq!(asset.bytes.as_ref(), b"same bytes");
    // Only pages can have more after the path; elsewhere it is part of the name.
    assert!(ctx.resolve("caf%C3%A9%20image%20%231.png#other").is_err());
    let second = ctx.resolve("café image #1.png").unwrap();
    assert!(
        matches!(second, ResolvedResource::Embedded { asset: reused, .. } if reused.digest == asset.digest)
    );
    assert_eq!(ctx.resource_count(), 1);
    assert_eq!(ctx.total_bytes(), 10);
}

#[test]
fn configured_search_paths_are_used_before_the_input_base() {
    let tree = TempTree::new();
    let base = tree.path().join("input");
    let search = tree.path().join("media");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir_all(&search).unwrap();
    fs::write(search.join("found.png"), b"found").unwrap();
    for name in ["found.png", "only.png"] {
        fs::write(base.join(name), b"base").unwrap();
    }
    let mut ctx = ConversionContext::new(ResourceOptions {
        input_base: base.clone(),
        allowed_roots: vec![tree.path().to_owned()],
        search_paths: vec![search],
        quotas: quotas(),
        source: Some("input.md".into()),
    })
    .unwrap();
    assert!(
        matches!(ctx.resolve("found.png").unwrap(), ResolvedResource::Embedded { asset, .. } if asset.bytes.as_ref() == b"found")
    );
    assert!(
        matches!(ctx.resolve("only.png").unwrap(), ResolvedResource::Embedded { asset, .. } if asset.bytes.as_ref() == b"base")
    );
    let found = |file: Result<(_, Vec<u8>), _>| file.unwrap().1;
    assert_eq!(
        found(ctx.find_source_file(Path::new("found.png"))),
        b"found"
    );
    assert_eq!(found(ctx.find_source_file(Path::new("only.png"))), b"base");
    // Included files are only where the text that names them is.
    assert_eq!(
        found(ctx.read_source_file(&base, Path::new("found.png"))),
        b"base"
    );
    fs::remove_file(base.join("found.png")).unwrap();
    assert!(ctx.read_source_file(&base, Path::new("found.png")).is_err());
}

#[test]
fn a_search_path_opens_no_file_outside_the_allowed_roots() {
    let tree = TempTree::new();
    let outside = TempTree::new();
    fs::write(outside.path().join("secret.txt"), "secret").unwrap();
    let secret = outside.path().join("secret.txt");
    let up = Path::new("..")
        .join(outside.path().file_name().unwrap())
        .join("secret.txt");
    let mut ctx = ConversionContext::new(ResourceOptions {
        input_base: tree.path().to_owned(),
        allowed_roots: vec![tree.path().to_owned()],
        search_paths: vec![tree.path().to_owned()],
        quotas: quotas(),
        source: None,
    })
    .unwrap();
    let mut targets = vec![secret.clone(), up];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&secret, tree.path().join("link.txt")).unwrap();
        targets.push("link.txt".into());
    }
    for target in targets {
        let error = ctx.find_source_file(&target).unwrap_err();
        assert_eq!(error.code, DiagnosticCode::ResourceDenied, "{target:?}");
        let error = ctx.resolve(target.to_str().unwrap()).unwrap_err();
        assert_eq!(error.code, DiagnosticCode::ResourceDenied, "{target:?}");
    }
}

#[test]
fn data_uris_decode_both_encodings_and_remote_links_are_never_fetched() {
    let tree = TempTree::new();
    let mut ctx = context(tree.path(), quotas());
    let data = ctx
        .resolve("data:text/plain;charset=utf-8,hello%20world#section")
        .unwrap();
    match data {
        ResolvedResource::Embedded { asset, fragment } => {
            assert_eq!(asset.bytes.as_ref(), b"hello world");
            assert_eq!(asset.media_type.as_deref(), Some("text/plain"));
            assert_eq!(fragment.as_deref(), Some("section"));
        }
        other => panic!("unexpected {other:?}"),
    }
    let base64 = ctx.resolve("DATA:text/plain;base64,aGVsbG8=").unwrap();
    assert!(
        matches!(base64, ResolvedResource::Embedded { asset, .. } if asset.bytes.as_ref() == b"hello")
    );
    let remote = ctx.resolve("https://example.invalid/a%zz#frag").unwrap();
    assert_eq!(
        remote,
        ResolvedResource::Remote(RemoteReference {
            uri: "https://example.invalid/a%zz#frag".into(),
            fragment: Some("frag".into())
        })
    );
    assert!(ctx.resolve("#section").is_err());
}

#[cfg(unix)]
#[test]
fn colons_and_percent_signs_can_be_part_of_a_file_name() {
    let tree = TempTree::new();
    fs::create_dir(tree.path().join("sub")).unwrap();
    let mut ctx = context(tree.path(), quotas());
    for name in [
        "photo 1:2.png",
        "12:30.png",
        "sub/b:c.png",
        "C:it.png",
        "C:\\it.png",
        ":.png",
        "a%zz.png",
    ] {
        fs::write(tree.path().join(name), name).unwrap();
        assert!(
            matches!(ctx.resolve(name).unwrap(), ResolvedResource::Embedded { asset, .. } if asset.bytes.as_ref() == name.as_bytes()),
            "{name}"
        );
    }
    for name in ["ab:c.png", "a.b:c", "zz:/a"] {
        assert!(
            matches!(ctx.resolve(name).unwrap(), ResolvedResource::Remote(_)),
            "{name}"
        );
    }
}

#[test]
fn explicit_roots_deny_absolute_paths_and_symlink_escapes() {
    let allowed = TempTree::new();
    let outside = TempTree::new();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"secret").unwrap();
    let mut ctx = context(allowed.path(), quotas());
    let denied = ctx.resolve(secret.to_str().unwrap()).unwrap_err();
    assert_eq!(denied.code, DiagnosticCode::ResourceDenied);
    assert_eq!(denied.source.as_deref(), Some("input.md"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&secret, allowed.path().join("escape.txt")).unwrap();
        assert_eq!(
            ctx.resolve("escape.txt").unwrap_err().code,
            DiagnosticCode::ResourceDenied
        );
        std::os::unix::fs::symlink("cycle-b", allowed.path().join("cycle-a")).unwrap();
        std::os::unix::fs::symlink("cycle-a", allowed.path().join("cycle-b")).unwrap();
        let cycle = ctx.resolve("cycle-a").unwrap_err();
        assert_eq!(cycle.code, DiagnosticCode::ResourceCycle);
        assert!(cycle.cause.is_some());
    }
}

#[test]
fn source_files_resolve_only_under_granted_roots_and_share_byte_quotas() {
    let allowed = TempTree::new();
    let outside = TempTree::new();
    fs::write(allowed.path().join("included.rst"), b"included text").unwrap();
    fs::write(outside.path().join("secret.rst"), b"secret").unwrap();
    let mut ctx = context(allowed.path(), quotas());
    let (path, bytes) = ctx
        .read_source_file(allowed.path(), Path::new("included.rst"))
        .unwrap();
    // The resolved path is canonical; on macOS the temporary directory is a symlink.
    assert_eq!(
        path,
        allowed.path().canonicalize().unwrap().join("included.rst")
    );
    assert_eq!(bytes, b"included text");
    assert_eq!(
        ctx.read_source_file(allowed.path(), &outside.path().join("secret.rst"))
            .unwrap_err()
            .code,
        DiagnosticCode::ResourceDenied
    );

    let mut limits = quotas();
    limits.max_total_bytes = 10;
    let mut limited = context(allowed.path(), limits);
    assert_eq!(
        limited
            .read_source_file(allowed.path(), Path::new("included.rst"))
            .unwrap_err()
            .code,
        DiagnosticCode::ResourceLimitExceeded
    );
}

#[test]
fn context_limits_are_applied_to_document_node_and_depth_validation() {
    let tree = TempTree::new();
    let document = Document {
        blocks: vec![Block::Para(vec![Inline::Str("x".into())])],
        ..Document::empty()
    };
    let mut depth_limits = quotas();
    depth_limits.max_depth = 0;
    let deep = context(tree.path(), depth_limits).validate_document(&document);
    assert!(
        deep.iter()
            .any(|d| d.code == DiagnosticCode::NestingLimitExceeded)
    );

    let mut node_limits = quotas();
    node_limits.max_nodes = 0;
    let exhausted = context(tree.path(), node_limits).validate_document(&document);
    assert!(
        exhausted
            .iter()
            .any(|d| d.code == DiagnosticCode::NodeLimitExceeded)
    );
}

#[test]
fn resource_and_conversion_quotas_report_source_and_cause() {
    let tree = TempTree::new();
    fs::write(tree.path().join("big.bin"), b"12345").unwrap();
    let mut limits = quotas();
    limits.max_resource_bytes = 4;
    let mut ctx = context(tree.path(), limits);
    let error = ctx.resolve("big.bin").unwrap_err();
    assert_eq!(error.code, DiagnosticCode::ResourceLimitExceeded);
    assert_eq!(error.source.as_deref(), Some("input.md"));
    assert!(error.to_string().contains("input.md"));

    let mut limits = quotas();
    limits.max_elapsed = Duration::ZERO;
    let mut timed = context(tree.path(), limits);
    assert_eq!(
        timed.resolve("https://example.org/x").unwrap_err().code,
        DiagnosticCode::ResourceTimeout
    );
}

#[test]
fn package_media_uses_the_same_store_and_quotas() {
    let tree = TempTree::new();
    let mut ctx = context(tree.path(), quotas());
    let one = ctx
        .register_internal(
            "package/media.png".into(),
            Some("image/png".into()),
            b"bytes".to_vec(),
        )
        .unwrap();
    let alias = ctx
        .register_internal(
            "package/alias.png".into(),
            Some("image/png".into()),
            b"bytes".to_vec(),
        )
        .unwrap();
    assert_eq!(one.digest, alias.digest);
    assert_eq!(ctx.resource_count(), 1);
    assert_eq!(ctx.total_bytes(), 5);
    assert_eq!(alias.logical_paths.len(), 2);
    let error = ctx
        .register_internal("../../escape".into(), None, vec![])
        .unwrap_err();
    assert_eq!(error.code, DiagnosticCode::InvalidMediaPath);
}

#[test]
fn data_and_package_resources_obey_per_resource_total_and_count_quotas() {
    let tree = TempTree::new();

    let mut per_resource = quotas();
    per_resource.max_resource_bytes = 3;
    let mut ctx = context(tree.path(), per_resource);
    assert_eq!(
        ctx.resolve("data:application/octet-stream,1234")
            .unwrap_err()
            .code,
        DiagnosticCode::ResourceLimitExceeded
    );

    let mut total = quotas();
    total.max_total_bytes = 5;
    let mut ctx = context(tree.path(), total);
    ctx.register_internal("package/first.bin".into(), None, b"1234".to_vec())
        .unwrap();
    assert_eq!(
        ctx.register_internal("package/second.bin".into(), None, b"56".to_vec())
            .unwrap_err()
            .code,
        DiagnosticCode::ResourceLimitExceeded
    );

    let mut count = quotas();
    count.max_resources = 1;
    let mut ctx = context(tree.path(), count);
    ctx.register_internal("package/first.bin".into(), None, b"one".to_vec())
        .unwrap();
    assert_eq!(
        ctx.register_internal("package/second.bin".into(), None, b"two".to_vec())
            .unwrap_err()
            .code,
        DiagnosticCode::ResourceLimitExceeded
    );
}

#[test]
fn malformed_data_and_unsafe_media_names_fail_closed() {
    let tree = TempTree::new();
    let mut ctx = context(tree.path(), quotas());
    let error = ctx.resolve("data:text/plain,%zz").unwrap_err();
    assert_eq!(error.code, DiagnosticCode::ResourceNotFound);
    assert_eq!(error.source.as_deref(), Some("input.md"));
    assert!(validate_media_name("images/ok.png").is_ok());
    for bad in [
        "../escape",
        "/absolute",
        "C:\\drive",
        "images//empty",
        "images/../escape",
        "",
    ] {
        assert!(
            validate_media_name(bad).is_err(),
            "accepted unsafe name {bad:?}"
        );
    }
}

#[test]
fn data_uris_are_read_as_leniently_as_in_pandoc() {
    let tree = TempTree::new();
    let mut ctx = context(tree.path(), quotas());
    let png = Some("image/png");
    for (uri, media_type, bytes) in [
        ("data:image/png;base64,YWJj", png, "abc"),
        ("data:image/png;base64,YW Jj", png, "abc"),
        ("data:image/png;base64,YWJj x", png, "abc"),
        ("data:image/png;base64,YW\nJj", png, "abc"),
        ("data:image/png;base64,Y@W!Jj", png, "abc"),
        ("data:image/png;base64,YW%4aj", png, "abc"),
        ("data:image/png;base64,=YWJj", png, "abc"),
        ("data:image/png;base64,YWI=YWJj", png, "ab"),
        ("data:image/png;base64,YWJ", png, "ab"),
        ("data:image/png;base64,Y", png, ""),
        ("data:image/png;base64,@@", png, ""),
        ("data:image/png;base64", png, ""),
        ("data:image/png; base64,YWJj", png, "abc"),
        ("data:image/png;base64;x,YWJj", png, "YWJj"),
        ("data:image/png#a,b", png, ""),
        ("data:text/plain", Some("text/plain"), ""),
        ("data:a b", Some("ab"), ""),
        ("data:base64,YWJj", Some("base64"), "YWJj"),
        ("data:,x", None, "x"),
        ("data:", None, ""),
    ] {
        let ResolvedResource::Embedded { asset, .. } = ctx.resolve(uri).unwrap() else {
            panic!("data URI should resolve: {uri:?}");
        };
        assert_eq!(asset.bytes.as_ref(), bytes.as_bytes(), "{uri}");
        // The same bytes keep the type of an earlier address if one has none.
        if media_type.is_some() {
            assert_eq!(asset.media_type.as_deref(), media_type, "{uri}");
        }
    }
    assert_eq!(
        ctx.resolve("data:%zz,x").unwrap_err().code,
        DiagnosticCode::ResourceNotFound
    );
}

#[test]
fn the_node_limit_grows_with_the_bytes_supplied() {
    let tree = TempTree::new();
    let mut limits = quotas();
    limits.max_input_bytes = 100_000_000;
    let max_nodes = |ctx: &ConversionContext| ctx.validation_limits().max_nodes;

    let mut ctx = context(tree.path(), limits);
    ctx.supply_input(1_000_000).unwrap();
    assert_eq!(max_nodes(&ctx), 17, "small inputs get the configured limit");
    ctx.supply_input(2_000_000).unwrap();
    assert_eq!(max_nodes(&ctx), 3 * 17);
    ctx.supply_input(90_000_000).unwrap();
    assert_eq!(max_nodes(&ctx), 32 * 17, "no input gets more than this");
    assert_eq!(
        ctx.supply_input(100_000_001).unwrap_err().code,
        DiagnosticCode::ResourceLimitExceeded
    );

    // A tiny archive can inflate to anything.
    let small = context(tree.path(), limits).node_allowance();
    assert_eq!(small.for_package(1_000_000), 17);
    assert_eq!(small.for_package(3_000_000), 3 * 17);
    assert_eq!(small.for_package(90_000_000), 4 * 17);
    assert_eq!(small.for_filled_table(), 5 * 17);

    // What an archive is padded with says nothing about its tables.
    let mut padded = context(tree.path(), limits);
    padded.supply_package(4_000_000).unwrap();
    assert_eq!(padded.node_allowance().for_filled_table(), 5 * 17);
    assert_eq!(padded.node_allowance().for_workbook(), 8 * 17);
    let mut text = context(tree.path(), limits);
    text.supply_input(4_000_000).unwrap();
    assert_eq!(text.node_allowance().for_filled_table(), 12 * 17);
}

#[test]
fn headings_and_tables_use_up_the_limit_sooner_than_paragraphs() {
    let tree = TempTree::new();
    let mut limits = quotas();
    limits.max_nodes = 1000;
    let messages = |block: Block, count: usize| {
        let mut document = Document::empty();
        document.blocks = vec![block; count];
        context(tree.path(), limits)
            .validate_document(&document)
            .into_iter()
            .map(|diagnostic| diagnostic.message)
            .collect::<Vec<_>>()
    };
    let paragraph = Block::Para(Vec::new());
    assert!(messages(paragraph.clone(), 1000).is_empty());
    assert_eq!(messages(paragraph, 1001).len(), 1);
    let heading = Block::Header(1, Attr::empty(), Vec::new());
    assert!(messages(heading.clone(), 240).is_empty());
    let found = messages(heading, 300);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("headings and tables"), "{found:?}");
}

#[test]
fn a_file_included_twice_raises_the_node_limit_once() {
    let tree = TempTree::new();
    fs::write(tree.path().join("part.rst"), vec![b'x'; 3_000_000]).unwrap();
    let mut limits = quotas();
    limits.max_resource_bytes = 4_000_000;
    limits.max_total_bytes = 40_000_000;
    let mut ctx = context(tree.path(), limits);
    for _ in 0..3 {
        ctx.read_source_file(tree.path(), Path::new("part.rst"))
            .unwrap();
        assert_eq!(ctx.validation_limits().max_nodes, 3 * 17);
    }
}
