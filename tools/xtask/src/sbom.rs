//! Generate a deterministic CycloneDX SBOM for the Folioforge CLI's runtime
//! dependency closure, using Cargo's resolved graph and Cargo.lock checksums.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const WORKSPACE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

pub fn write(output: &Path, target: Option<&str>) -> Result<(), String> {
    let mut command = Command::new("cargo");
    command
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--offline",
            "--manifest-path",
        ])
        .arg(PathBuf::from(WORKSPACE).join("Cargo.toml"));
    if let Some(target) = target {
        command.args(["--filter-platform", target]);
    }
    let metadata = command
        .output()
        .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
    if !metadata.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&metadata.stderr)
        ));
    }
    let metadata: Value = serde_json::from_slice(&metadata.stdout)
        .map_err(|error| format!("cannot parse cargo metadata: {error}"))?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| "cargo metadata has no packages array".to_owned())?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or_else(|| "cargo metadata has no resolved graph".to_owned())?;
    let workspace_members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .ok_or_else(|| "cargo metadata has no workspace members".to_owned())?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let root = packages
        .iter()
        .find(|package| {
            package["name"] == "folio-cli"
                && package["id"]
                    .as_str()
                    .is_some_and(|id| workspace_members.contains(id))
        })
        .ok_or_else(|| "folio-cli workspace package is missing".to_owned())?;
    let root_id = root["id"]
        .as_str()
        .ok_or_else(|| "folio-cli has no Cargo package id".to_owned())?;
    let node_by_id: BTreeMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| Some((node["id"].as_str()?, node)))
        .collect();
    let package_by_id: BTreeMap<&str, &Value> = packages
        .iter()
        .filter_map(|package| Some((package["id"].as_str()?, package)))
        .collect();
    let checksums = lock_checksums(&PathBuf::from(WORKSPACE).join("Cargo.lock"))?;

    let mut included = BTreeSet::from([root_id]);
    let mut queue = VecDeque::from([root_id]);
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    while let Some(parent_id) = queue.pop_front() {
        let node = node_by_id
            .get(parent_id)
            .ok_or_else(|| format!("resolved graph is missing package {parent_id}"))?;
        let deps = node["deps"]
            .as_array()
            .ok_or_else(|| format!("resolved node {parent_id} has no dependency list"))?;
        let parent_ref = package_ref(package_by_id[parent_id])?;
        for dep in deps {
            if !is_runtime_dependency(dep) {
                continue;
            }
            let dep_id = dep["pkg"]
                .as_str()
                .ok_or_else(|| format!("dependency of {parent_id} has no package id"))?;
            let dependency = package_by_id
                .get(dep_id)
                .ok_or_else(|| format!("dependency package {dep_id} is missing"))?;
            let dependency_ref = package_ref(dependency)?;
            edges
                .entry(parent_ref.clone())
                .or_default()
                .insert(dependency_ref);
            if included.insert(dep_id) {
                queue.push_back(dep_id);
            }
        }
    }

    let root_ref = package_ref(root)?;
    for id in &included {
        edges.entry(package_ref(package_by_id[id])?).or_default();
    }
    let mut components = Vec::new();
    let mut refs = BTreeSet::from([root_ref.clone()]);
    for id in included.iter().copied().filter(|id| *id != root_id) {
        let package = package_by_id[id];
        let bom_ref = package_ref(package)?;
        if !refs.insert(bom_ref.clone()) {
            return Err(format!("duplicate Cargo package reference {bom_ref}"));
        }
        let mut component = json!({
            "type": "library",
            "name": package["name"],
            "version": package["version"],
            "bom-ref": bom_ref,
            "purl": bom_ref,
        });
        add_license(&mut component, package);
        if let Some(source) = package["source"].as_str() {
            component["properties"] = json!([{"name":"cargo:source","value":source}]);
        }
        if let Some(checksum) = package["checksum"].as_str().or_else(|| {
            checksums
                .get(&(
                    package["name"].as_str()?.to_owned(),
                    package["version"].as_str()?.to_owned(),
                ))
                .map(String::as_str)
        }) {
            component["hashes"] = json!([{"alg":"SHA-256","content":checksum}]);
        }
        components.push(component);
    }
    components.sort_by(|left, right| left["bom-ref"].as_str().cmp(&right["bom-ref"].as_str()));

    let mut root_component = json!({
        "type": "application",
        "name": "Folioforge",
        "version": root["version"],
        "bom-ref": root_ref,
        "purl": package_ref(root)?,
    });
    add_license(&mut root_component, root);
    root_component["properties"] = json!([{
        "name":"folioforge:target",
        "value":target.unwrap_or("all-targets")
    }]);
    let mut dependencies: Vec<Value> = edges
        .into_iter()
        .map(|(reference, dependencies)| {
            json!({"ref":reference,"dependsOn":dependencies.into_iter().collect::<Vec<_>>()})
        })
        .collect();
    dependencies.sort_by(|left, right| left["ref"].as_str().cmp(&right["ref"].as_str()));
    let document = json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": {
            "component": root_component,
            "tools": {"components": [{"type":"application","name":"folioforge-xtask-sbom","version":"0.1.0"}]}
        },
        "components": components,
        "dependencies": dependencies,
    });
    let encoded = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("cannot serialize CycloneDX SBOM: {error}"))?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    fs::write(output, encoded)
        .map_err(|error| format!("cannot write {}: {error}", output.display()))
}

fn package_ref(package: &Value) -> Result<String, String> {
    let name = package["name"]
        .as_str()
        .ok_or_else(|| "Cargo package has no name".to_owned())?;
    let version = package["version"]
        .as_str()
        .ok_or_else(|| format!("Cargo package {name} has no version"))?;
    Ok(format!("pkg:cargo/{name}@{}", version.replace('+', "%2B")))
}

fn is_runtime_dependency(dependency: &Value) -> bool {
    dependency["dep_kinds"].as_array().is_some_and(|kinds| {
        kinds
            .iter()
            .any(|kind| kind["kind"].is_null() || kind["kind"].as_str() == Some("normal"))
    })
}

fn add_license(component: &mut Value, package: &Value) {
    if let Some(license) = package["license"].as_str() {
        // Some older Cargo manifests use `/` to mean either license even
        // though SPDX expressions use the explicit `OR` operator.
        let expression = license
            .split('/')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" OR ");
        component["licenses"] = json!([{"expression":expression}]);
    }
}

fn lock_checksums(path: &Path) -> Result<BTreeMap<(String, String), String>, String> {
    let lock = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut checksums = BTreeMap::new();
    for section in lock.split("[[package]]").skip(1) {
        let mut name = None;
        let mut version = None;
        let mut checksum = None;
        for line in section.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "name" => name = Some(value.to_owned()),
                "version" => version = Some(value.to_owned()),
                "checksum" => checksum = Some(value.to_owned()),
                _ => {}
            }
        }
        if let (Some(name), Some(version), Some(checksum)) = (name, version, checksum) {
            checksums.insert((name, version), checksum);
        }
    }
    Ok(checksums)
}

#[cfg(test)]
mod tests {
    use super::{lock_checksums, package_ref};
    use serde_json::json;

    #[test]
    fn package_reference_uses_cargo_purl() {
        assert_eq!(
            package_ref(&json!({"name":"folio-cli","version":"0.1.0"})).unwrap(),
            "pkg:cargo/folio-cli@0.1.0"
        );
        assert_eq!(
            package_ref(&json!({"name":"demo","version":"1.0.0+meta"})).unwrap(),
            "pkg:cargo/demo@1.0.0%2Bmeta"
        );
    }

    #[test]
    fn development_dependencies_are_excluded_from_runtime_sbom() {
        assert!(super::is_runtime_dependency(
            &json!({"dep_kinds":[{"kind":null}]})
        ));
        assert!(super::is_runtime_dependency(
            &json!({"dep_kinds":[{"kind":"normal"}]})
        ));
        assert!(!super::is_runtime_dependency(
            &json!({"dep_kinds":[{"kind":"dev"}]})
        ));
    }

    #[test]
    fn legacy_cargo_slash_separators_become_spdx_or_expressions() {
        let mut component = json!({});
        super::add_license(&mut component, &json!({"license":"Apache-2.0 / MIT"}));
        assert_eq!(component["licenses"][0]["expression"], "Apache-2.0 OR MIT");
    }

    #[test]
    fn parses_registry_checksums_from_lockfile_sections() {
        let lock = "[[package]]\nname = \"base64\"\nversion = \"0.22.1\"\nsource = \"registry+https://example.invalid\"\nchecksum = \"deadbeef\"\n\n[[package]]\nname = \"folio-cli\"\nversion = \"0.1.0\"\n";
        let path =
            std::env::temp_dir().join(format!("folioforge-lock-{}.toml", std::process::id()));
        std::fs::write(&path, lock).unwrap();
        let checksums = lock_checksums(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            checksums[&(String::from("base64"), String::from("0.22.1"))],
            "deadbeef"
        );
        assert!(!checksums.contains_key(&(String::from("folio-cli"), String::from("0.1.0"))));
    }
}
