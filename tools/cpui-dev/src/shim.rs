//! Generates a small cdylib wrapper for an app module in `target/cpui-dev/<name>`.
//!
//! `--example <name>` or `--bin <name>` compiles a target annotated with `#[cpui::hmr]`: the
//! target and its source files are copied into the shim, and its dependencies are discovered from
//! the package manifest and scanned source crates. Without either flag, a unique binary target
//! is selected automatically. Everything is driven by `cargo metadata`; no wrapper crate is
//! checked in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use syn::visit::Visit;

use crate::build::BuildConfig;

/// Generates the shim for `config` and points the build at it.
pub fn prepare(config: &mut BuildConfig) -> Result<(), String> {
    if config.request.is_none() {
        config.request = Some(crate::build::BuildRequest {
            package: config.package.clone(),
            manifest_path: config.manifest_path.clone(),
            watch: config.watch.clone(),
            cwd: config.cwd.clone(),
            example: config.example.clone(),
            bin: config.bin.clone(),
        });
    }
    let metadata = cargo_metadata(config)?;
    let workspace_root = string_field(&metadata, "workspace_root")?;
    let target_directory = string_field(&metadata, "target_directory")?;
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "cargo metadata has no packages".to_owned())?;
    let package = select_package(packages, config)?;
    let package_name = string_field(package, "name")?;
    let package_manifest = PathBuf::from(string_field(package, "manifest_path")?);
    if let Some(example) = config.example.clone() {
        return prepare_target(
            config,
            packages,
            package,
            &workspace_root,
            &target_directory,
            &package_manifest,
            "example",
            &example,
        );
    }
    if let Some(bin) = config.bin.clone() {
        return prepare_target(
            config,
            packages,
            package,
            &workspace_root,
            &target_directory,
            &package_manifest,
            "bin",
            &bin,
        );
    }
    let targets = package
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("package `{package_name}` has no targets"))?;
    let bins: Vec<&Value> = targets
        .iter()
        .filter(|target| {
            target
                .get("kind")
                .and_then(Value::as_array)
                .is_some_and(|kind| kind.iter().any(|kind| kind.as_str() == Some("bin")))
        })
        .collect();
    let default_bin = match bins.as_slice() {
        [only] => only.get("name").and_then(Value::as_str).map(str::to_owned),
        _ => bins.iter().find_map(|target| {
            (target.get("name").and_then(Value::as_str) == Some(package_name.as_str()))
                .then(|| package_name.clone())
        }),
    };
    if let Some(bin) = default_bin {
        return prepare_target(
            config,
            packages,
            package,
            &workspace_root,
            &target_directory,
            &package_manifest,
            "bin",
            &bin,
        );
    }
    Err(format!(
        "pass `--example <name>` or `--bin <name>` for a target annotated with `#[cpui::hmr]` (package `{package_name}`)"
    ))
}

fn write_features(cargo: &mut String, package: &Value) {
    let features = package.get("features").and_then(Value::as_object);
    let mut defaults = vec!["\"cpui-hmr-shim\"".to_owned()];
    if let Some(values) = features.and_then(|map| map.get("default")).and_then(Value::as_array) {
        for value in values.iter().filter_map(Value::as_str) {
            if value != "cpui-hmr-shim" {
                defaults.push(toml_string(value));
            }
        }
    }
    cargo.push_str("[features]\n");
    cargo.push_str(&format!("default = [{}]\n", defaults.join(", ")));
    cargo.push_str("cpui-hmr-shim = []\n");
    if let Some(map) = features {
        for (name, values) in map {
            if name == "default" || name == "cpui-hmr-shim" {
                continue;
            }
            let list: Vec<String> = values
                .as_array()
                .map(|values| values.iter().filter_map(Value::as_str).map(toml_string).collect())
                .unwrap_or_default();
            cargo.push_str(&format!("{} = [{}]\n", toml_string(name), list.join(", ")));
        }
    }
    cargo.push('\n');
}

fn workspace_profiles(workspace_root: &str) -> String {
    let Ok(text) = std::fs::read_to_string(Path::new(workspace_root).join("Cargo.toml")) else {
        return String::new();
    };
    let mut out = String::new();
    let mut copying = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            copying = trimmed.starts_with("[profile.");
        }
        if copying {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn prepare_target(
    config: &mut BuildConfig,
    packages: &[Value],
    package: &Value,
    workspace_root: &str,
    target_directory: &str,
    package_manifest: &Path,
    kind: &str,
    target_name: &str,
) -> Result<(), String> {
    let package_name = string_field(package, "name")?;
    let package_dir = package_manifest
        .parent()
        .ok_or_else(|| format!("package `{package_name}` has no directory"))?
        .to_path_buf();
    let targets = package
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("package `{package_name}` has no targets"))?;
    let explicit_watch = config.watch.clone();
    let edition = package.get("edition").and_then(Value::as_str).unwrap_or("2024");
    let target = targets
        .iter()
        .find(|target| {
            target.get("name").and_then(Value::as_str) == Some(target_name)
                && target
                    .get("kind")
                    .and_then(Value::as_array)
                    .is_some_and(|kinds| kinds.iter().any(|value| value.as_str() == Some(kind)))
        })
        .ok_or_else(|| format!("package `{package_name}` has no {kind} `{target_name}`"))?;
    let source = PathBuf::from(string_field(target, "src_path")?);
    let source = std::fs::canonicalize(&source).unwrap_or(source);
    if !source.is_file() {
        return Err(format!("{kind} source {} does not exist", source.display()));
    }
    let root_dir = source
        .parent()
        .ok_or_else(|| format!("{kind} source {} has no directory", source.display()))?
        .to_path_buf();
    let name = generated_name(target_name);
    let target = PathBuf::from(target_directory).join("cpui-dev").join(&name);
    let src = target.join("src");
    std::fs::create_dir_all(&src)
        .map_err(|error| format!("cannot create {}: {error}", src.display()))?;

    let cpui_view = workspace_package(packages, "cpui-view")
        .or_else(|| declared_dependency_path(package, "cpui-view"))
        .or_else(|| {
            let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cpui-view");
            local.exists().then_some(local)
        })
        .ok_or_else(|| "cannot find the cpui-view package".to_owned())?;
    let cpui = workspace_package(packages, "cpui")
        .or_else(|| (package_name == "cpui").then(|| package_dir.clone()));

    let mut crates = BTreeSet::new();
    let mut files = BTreeSet::new();
    collect_example_files(&source, &mut files, &mut crates);
    let dependencies = example_dependencies(package, &crates, &cpui_view, cpui.as_deref())?;

    let shim_package = format!("{name}-module");
    let shim_lib = format!("{}_module", crate_name(&name));
    let mut cargo = String::new();
    cargo.push_str("[package]\n");
    cargo.push_str(&format!("name = {}\n", toml_string(&shim_package)));
    cargo.push_str(&format!(
        "version = \"0.0.0\"\nedition = {}\npublish = false\n\n",
        toml_string(edition)
    ));
    cargo.push_str("[lib]\n");
    cargo.push_str(&format!("name = {}\n", toml_string(&shim_lib)));
    cargo.push_str("crate-type = [\"cdylib\"]\n\n");
    write_features(&mut cargo, package);
    let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, line, target) in dependencies {
        let section = match target {
            Some(target) => format!("target.'{target}'.dependencies"),
            None => "dependencies".to_owned(),
        };
        sections.entry(section).or_default().push(format!("{key} = {line}"));
    }
    for (section, lines) in sections {
        cargo.push_str(&format!("[{section}]\n"));
        for line in lines {
            cargo.push_str(&line);
            cargo.push('\n');
        }
        cargo.push('\n');
    }
    cargo.push_str("[workspace]\n");
    cargo.push_str(&workspace_profiles(workspace_root));
    std::fs::write(target.join("Cargo.toml"), cargo)
        .map_err(|error| format!("cannot write shim manifest: {error}"))?;

    let paths = crate::build::ShimPaths {
        root_dir,
        entry: source,
        include_dir: src.join("include"),
        lib_rs: src.join("lib.rs"),
    };
    sync_shim(&paths)?;
    config.shim = Some(paths);

    let workspace_lock = Path::new(workspace_root).join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, target.join("Cargo.lock"));
    }

    let mut watch = config.watch.clone();
    watch.push(package_dir.clone());
    watch.push(package_manifest.to_path_buf());
    let workspace_manifest = Path::new(workspace_root).join("Cargo.toml");
    if workspace_manifest.is_file() {
        watch.push(workspace_manifest);
    }
    if let Some(shim) = &config.shim {
        watch.push(shim.root_dir.clone());
    }
    let mut seen = BTreeSet::new();
    config.watch = watch.into_iter().filter(|path| seen.insert(path.clone())).collect();
    config.package = None;
    config.manifest_path = Some(target.join("Cargo.toml"));
    config.cwd = PathBuf::from(workspace_root);
    config.target_dir = Some(PathBuf::from(target_directory));
    config.module_name = Some(name);
    config.explicit_watch = explicit_watch;
    config.shim_lib = Some(shim_lib);
    Ok(())
}

/// Regenerates the shim manifest and sources from the original CLI selection.
///
/// Called before every rebuild so dependency and feature changes in `Cargo.toml` reach the
/// running module without restarting the host.
pub fn refresh(config: &mut BuildConfig) -> Result<(), String> {
    let Some(request) = config.request.clone() else {
        return Ok(());
    };
    let mut fresh = BuildConfig {
        package: request.package,
        manifest_path: request.manifest_path,
        watch: request.watch,
        cwd: request.cwd,
        example: request.example,
        bin: request.bin,
        ..BuildConfig::default()
    };
    prepare(&mut fresh)?;
    *config = fresh;
    Ok(())
}

/// Re-copies the generated shim's source files from the live target tree.
///
/// Called before every build so edits, added modules and deletions reach the module instead of
/// compiling the copies made at startup.
pub fn sync_shim(paths: &crate::build::ShimPaths) -> Result<(), String> {
    let mut files = BTreeSet::new();
    let mut crates = BTreeSet::new();
    collect_example_files(&paths.entry, &mut files, &mut crates);
    if paths.include_dir.exists() {
        std::fs::remove_dir_all(&paths.include_dir)
            .map_err(|error| format!("cannot clear {}: {error}", paths.include_dir.display()))?;
    }
    std::fs::create_dir_all(&paths.include_dir)
        .map_err(|error| format!("cannot create {}: {error}", paths.include_dir.display()))?;
    for file in &files {
        let relative = file.strip_prefix(&paths.root_dir).map_err(|_| {
            format!(
                "{} is outside the source directory {}",
                file.display(),
                paths.root_dir.display()
            )
        })?;
        if relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return Err(format!(
                "{} escapes the source directory {}",
                file.display(),
                paths.root_dir.display()
            ));
        }
        let destination = paths.include_dir.join(relative);
        if !destination.starts_with(&paths.include_dir) {
            return Err(format!(
                "{} escapes the shim source directory",
                file.display()
            ));
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        let bytes = std::fs::read(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let bytes = if file == &paths.entry {
            normalize_main_source(&String::from_utf8_lossy(&bytes)).into_bytes()
        } else {
            bytes
        };
        std::fs::write(&destination, bytes)
            .map_err(|error| format!("cannot write {}: {error}", destination.display()))?;
    }
    let relative = paths.entry.strip_prefix(&paths.root_dir).map_err(|_| {
        format!(
            "{} is outside the source directory {}",
            paths.entry.display(),
            paths.root_dir.display()
        )
    })?;
    let source_text = format!(
        "// Generated by cpui-dev. Changes here are overwritten.\n\ninclude!({});\n",
        rust_string(&format!("include/{}", path_string(relative)))
    );
    if let Some(parent) = paths.lib_rs.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    std::fs::write(&paths.lib_rs, source_text)
        .map_err(|error| format!("cannot write shim source: {error}"))
}

fn normalize_main_source(text: &str) -> String {
    let mut out = String::new();
    let mut skipping_attr = false;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if skipping_attr {
            if trimmed.contains(']') {
                skipping_attr = false;
            }
            continue;
        }
        if index == 0 && trimmed.starts_with("#!") && !trimmed.starts_with("#![") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("//!") {
            out.push_str(indent);
            out.push_str("//");
            out.push_str(rest);
            out.push('\n');
            continue;
        }
        if trimmed.starts_with("#![") {
            if !trimmed.ends_with(']') {
                skipping_attr = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn collect_example_files(
    source: &Path,
    files: &mut BTreeSet<PathBuf>,
    crates: &mut BTreeSet<String>,
) {
    let raw = if source.is_absolute() {
        source.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(source)
    };
    let source = std::fs::canonicalize(&raw).unwrap_or(raw);
    let module_dir = source.parent().unwrap_or(Path::new(".")).to_path_buf();
    collect_rust_file(&source, &module_dir, files, crates);
}

fn collect_rust_file(
    source: &Path,
    module_dir: &Path,
    files: &mut BTreeSet<PathBuf>,
    crates: &mut BTreeSet<String>,
) {
    let source = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    if !files.insert(source.clone()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&source) else {
        return;
    };
    scan_crates(&text, crates);
    let Ok(file) = syn::parse_file(&text) else {
        return;
    };
    let file_parent = source.parent().unwrap_or(Path::new(".")).to_path_buf();
    collect_rust_items(&file.items, &file_parent, module_dir, files, crates);
}

fn collect_rust_items(
    items: &[syn::Item],
    file_parent: &Path,
    module_dir: &Path,
    files: &mut BTreeSet<PathBuf>,
    crates: &mut BTreeSet<String>,
) {
    for item in items {
        match item {
            syn::Item::Mod(module) => {
                let path_attr = path_attribute(&module.attrs);
                let name = module.ident.to_string();
                if let Some((_, inner)) = &module.content {
                    let child_dir = match &path_attr {
                        Some(path) => module_dir.join(path),
                        None => module_dir.join(&name),
                    };
                    collect_rust_items(inner, file_parent, &child_dir, files, crates);
                } else {
                    let candidate = if let Some(path) = path_attr {
                        let candidate = module_dir.join(path);
                        candidate.is_file().then_some(candidate)
                    } else {
                        let flat = module_dir.join(format!("{name}.rs"));
                        let nested = module_dir.join(&name).join("mod.rs");
                        flat.is_file()
                            .then_some(flat)
                            .or_else(|| nested.is_file().then_some(nested))
                    };
                    if let Some(candidate) = candidate {
                        let candidate = std::fs::canonicalize(&candidate).unwrap_or(candidate);
                        let child_dir = if candidate.file_name().and_then(|name| name.to_str())
                            == Some("mod.rs")
                        {
                            candidate.parent().unwrap_or(module_dir).to_path_buf()
                        } else {
                            candidate.parent().unwrap_or(module_dir).join(&name)
                        };
                        collect_rust_file(&candidate, &child_dir, files, crates);
                    }
                }
            }
            syn::Item::Macro(item) if item.mac.path.is_ident("include") => {
                if let Ok(path) = syn::parse2::<syn::LitStr>(item.mac.tokens.clone()) {
                    let candidate = file_parent.join(path.value());
                    if candidate.is_file() {
                        collect_rust_file(&candidate, module_dir, files, crates);
                    }
                }
            }
            _ => {
                let mut visitor = IncludeVisitor {
                    file_parent,
                    module_dir,
                    files,
                    crates,
                };
                visitor.visit_item(item);
            }
        }
    }
}

struct IncludeVisitor<'a> {
    file_parent: &'a Path,
    module_dir: &'a Path,
    files: &'a mut BTreeSet<PathBuf>,
    crates: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for IncludeVisitor<'_> {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("include")
            && let Ok(path) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
        {
            let candidate = self.file_parent.join(path.value());
            if candidate.is_file() {
                collect_rust_file(&candidate, self.module_dir, self.files, self.crates);
            }
        }
        syn::visit::visit_macro(self, mac);
    }
}

fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("path") {
            continue;
        }
        let syn::Meta::NameValue(named) = &attr.meta else {
            continue;
        };
        let syn::Expr::Lit(expr) = &named.value else {
            continue;
        };
        let syn::Lit::Str(text) = &expr.lit else {
            continue;
        };
        return Some(text.value());
    }
    None
}

fn scan_crates(text: &str, crates: &mut BTreeSet<String>) {
    let mut previous = String::new();
    let mut expect_extern_crate = false;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let token = &text[start..i];
            let mut next = i;
            while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                next += 1;
            }
            let followed_by_path = text[next..].starts_with("::");
            let keyword = matches!(
                token,
                "self" | "super" | "crate" | "std" | "core" | "alloc" | "Self" | "use" | "extern"
            );
            if expect_extern_crate {
                expect_extern_crate = false;
                if !keyword {
                    crates.insert(token.to_owned());
                }
            }
            if !keyword && (followed_by_path || previous == "use" || previous == "extern") {
                crates.insert(token.to_owned());
            }
            if token == "crate" && previous == "extern" {
                expect_extern_crate = true;
            }
            previous = token.to_owned();
        } else {
            if !bytes[i].is_ascii_whitespace() {
                previous.clear();
            }
            i += 1;
        }
    }
}

fn example_dependencies(
    package: &Value,
    crates: &BTreeSet<String>,
    cpui_view: &Path,
    cpui: Option<&Path>,
) -> Result<Vec<(String, String, Option<String>)>, String> {
    let mut dependencies = Vec::new();
    let mut added: BTreeSet<(String, Option<String>)> = BTreeSet::new();
    let mut add = |key: String, line: String, target: Option<String>| {
        if added.insert((key.clone(), target.clone())) {
            dependencies.push((key, line, target));
        }
    };
    add(
        "cpui-view".to_owned(),
        format!("{{ path = {} }}", toml_string(&path_string(cpui_view))),
        None,
    );
    let declared = package.get("dependencies").and_then(Value::as_array);
    if let Some(list) = declared {
        for entry in list {
            if entry.get("kind").and_then(Value::as_str).is_some() {
                continue;
            }
            if let Some((key, line)) = dependency_line(entry) {
                let target = entry.get("target").and_then(Value::as_str).map(str::to_owned);
                add(key, line, target);
            }
        }
    }
    let push_declared = |name: &str, add: &mut dyn FnMut(String, String, Option<String>)| {
        let Some(list) = declared else { return };
        for entry in list {
            let actual = entry.get("name").and_then(Value::as_str).unwrap_or_default();
            let rename = entry.get("rename").and_then(Value::as_str);
            let crate_name = rename.unwrap_or(actual).replace('-', "_");
            let matches = crate_name == name || actual.replace('-', "_") == name || actual == name;
            let kind = entry.get("kind").and_then(Value::as_str);
            if !matches || kind == Some("build") {
                continue;
            }
            if let Some((key, line)) = dependency_line(entry) {
                let target = entry.get("target").and_then(Value::as_str).map(str::to_owned);
                add(key, line, target);
            }
        }
    };
    // `cpui` comes from the package's declaration when it has one; the cpui package itself
    // and workspace examples fall back to the workspace cpui crate.
    let mut handled = false;
    push_declared("cpui", &mut |key, line, target| {
        handled = true;
        add(key, line, target);
    });
    if !handled
        && (crates.contains("cpui") || string_field(package, "name").as_deref() == Ok("cpui"))
    {
        let Some(cpui) = cpui else {
            let name = string_field(package, "name").unwrap_or_default();
            return Err(format!(
                "package `{name}` uses cpui but does not declare it as a dependency"
            ));
        };
        add(
            "cpui".to_owned(),
            format!("{{ path = {} }}", toml_string(&path_string(cpui))),
            None,
        );
    }
    let mut handled = false;
    push_declared("serde", &mut |key, line, target| {
        handled = true;
        add(key, line, target);
    });
    if !handled {
        add(
            "serde".to_owned(),
            "{ version = \"1\", features = [\"derive\"] }".to_owned(),
            None,
        );
    }
    for name in crates {
        if matches!(name.as_str(), "cpui" | "serde" | "cpui_view") {
            continue;
        }
        push_declared(name, &mut |key, line, target| {
            add(key, line, target);
        });
    }
    if let Some((lib_name, dir)) = package_lib(package) {
        let lib_ident = lib_name.replace('-', "_");
        let package_ident = string_field(package, "name").unwrap_or_default().replace('-', "_");
        if crates.contains(&lib_ident) || crates.contains(&package_ident) {
            add(
                string_field(package, "name").unwrap_or_default(),
                format!("{{ path = {} }}", toml_string(&path_string(&dir))),
                None,
            );
        }
    }
    Ok(dependencies)
}

fn package_lib(package: &Value) -> Option<(String, PathBuf)> {
    let manifest = PathBuf::from(package.get("manifest_path")?.as_str()?);
    let dir = manifest.parent()?.to_path_buf();
    let targets = package.get("targets")?.as_array()?;
    let target = targets.iter().find(|target| {
        target.get("kind").and_then(Value::as_array).is_some_and(|kind| {
            kind.iter().any(|kind| matches!(kind.as_str(), Some("lib" | "rlib")))
        })
    })?;
    let name = target.get("name")?.as_str()?.to_owned();
    Some((name, dir))
}

fn dependency_line(entry: &Value) -> Option<(String, String)> {
    let name = entry.get("name").and_then(Value::as_str)?;
    let key = entry.get("rename").and_then(Value::as_str).unwrap_or(name).to_owned();
    let mut fields = Vec::new();
    if key != name {
        fields.push(format!("package = {}", toml_string(name)));
    }
    if let Some(path) = entry.get("path").and_then(Value::as_str) {
        fields.push(format!("path = {}", toml_string(&path.replace('\\', "/"))));
    } else if let Some(source) = entry.get("source").and_then(Value::as_str) {
        if let Some(git) = source.strip_prefix("git+") {
            let (before, commit) = git.split_once('#').unwrap_or((git, ""));
            let (url, query) = before.split_once('?').unwrap_or((before, ""));
            fields.push(format!("git = {}", toml_string(url)));
            let mut branch = None;
            let mut tag = None;
            let mut rev = None;
            for pair in query.split('&').filter(|pair| !pair.is_empty()) {
                if let Some((key, value)) = pair.split_once('=') {
                    match key {
                        "branch" => branch = Some(value),
                        "tag" => tag = Some(value),
                        "rev" => rev = Some(value),
                        _ => {}
                    }
                }
            }
            if let Some(branch) = branch {
                fields.push(format!("branch = {}", toml_string(branch)));
            } else if let Some(tag) = tag {
                fields.push(format!("tag = {}", toml_string(tag)));
            } else if let Some(rev) = rev {
                fields.push(format!("rev = {}", toml_string(rev)));
            } else if !commit.is_empty() {
                fields.push(format!("rev = {}", toml_string(commit)));
            }
        } else {
            let req = entry.get("req").and_then(Value::as_str)?;
            fields.push(format!("version = {}", toml_string(req)));
        }
    } else {
        let req = entry.get("req").and_then(Value::as_str)?;
        fields.push(format!("version = {}", toml_string(req)));
    }
    if let Some(registry) = entry.get("registry").and_then(Value::as_str) {
        fields.push(format!("registry = {}", toml_string(registry)));
    }
    if entry.get("uses_default_features").and_then(Value::as_bool) == Some(false) {
        fields.push("default-features = false".to_owned());
    }
    if entry.get("optional").and_then(Value::as_bool) == Some(true) {
        fields.push("optional = true".to_owned());
    }
    if let Some(features) = entry.get("features").and_then(Value::as_array) {
        let names: Vec<String> =
            features.iter().filter_map(Value::as_str).map(toml_string).collect();
        if !names.is_empty() {
            fields.push(format!("features = [{}]", names.join(", ")));
        }
    }
    Some((key, format!("{{ {} }}", fields.join(", "))))
}

fn declared_dependency_path(package: &Value, name: &str) -> Option<PathBuf> {
    let dependencies = package.get("dependencies").and_then(Value::as_array)?;
    for entry in dependencies {
        let actual = entry.get("name").and_then(Value::as_str)?;
        let rename = entry.get("rename").and_then(Value::as_str);
        let crate_name = rename.unwrap_or(actual).replace('-', "_");
        if crate_name == name.replace('-', "_")
            || actual.replace('-', "_") == name.replace('-', "_")
        {
            if let Some(path) = entry.get("path").and_then(Value::as_str) {
                return Some(PathBuf::from(path));
            }
        }
    }
    None
}

fn cargo_metadata(config: &BuildConfig) -> Result<Value, String> {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(&config.cwd)
        .arg("metadata")
        .arg("--no-deps")
        .arg("--format-version=1");
    if let Some(manifest) = &config.manifest_path {
        command.arg("--manifest-path").arg(manifest);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cannot parse cargo metadata: {error}"))
}

fn select_package<'a>(packages: &'a [Value], config: &BuildConfig) -> Result<&'a Value, String> {
    if let Some(name) = &config.package {
        return packages
            .iter()
            .find(|package| package.get("name").and_then(Value::as_str) == Some(name.as_str()))
            .ok_or_else(|| format!("package `{name}` is not in this workspace"));
    }
    if let Some((kind, target_name)) = config
        .example
        .as_deref()
        .map(|name| ("example", name))
        .or_else(|| config.bin.as_deref().map(|name| ("bin", name)))
    {
        let mut matches = packages.iter().filter(|package| {
            package.get("targets").and_then(Value::as_array).is_some_and(|targets| {
                targets.iter().any(|target| {
                    target.get("name").and_then(Value::as_str) == Some(target_name)
                        && target.get("kind").and_then(Value::as_array).is_some_and(|kinds| {
                            kinds.iter().any(|value| value.as_str() == Some(kind))
                        })
                })
            })
        });
        if let Some(package) = matches.next() {
            if matches.next().is_none() {
                return Ok(package);
            }
        }
        return Err(format!(
            "several packages have {kind} `{target_name}`; pass `-p <package>`"
        ));
    }
    let cwd = std::fs::canonicalize(&config.cwd).unwrap_or_else(|_| config.cwd.clone());
    let mut best: Option<(usize, &Value)> = None;
    for package in packages {
        let Some(manifest) = package.get("manifest_path").and_then(Value::as_str) else {
            continue;
        };
        let Some(dir) = Path::new(manifest).parent() else {
            continue;
        };
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if cwd.starts_with(&dir) {
            let depth = dir.components().count();
            if best.is_none_or(|(best_depth, _)| depth > best_depth) {
                best = Some((depth, package));
            }
        }
    }
    best.map(|(_, package)| package)
        .ok_or_else(|| "pass `-p <package>` to select the app package".to_owned())
}

fn generated_name(base: &str) -> String {
    if base.starts_with("cpui-dev-") {
        base.to_owned()
    } else {
        format!("cpui-dev-{base}")
    }
}

fn workspace_package(packages: &[Value], name: &str) -> Option<PathBuf> {
    for package in packages {
        if package.get("name").and_then(Value::as_str) != Some(name) {
            continue;
        }
        return package
            .get("manifest_path")
            .and_then(Value::as_str)
            .and_then(|manifest| Path::new(manifest).parent())
            .map(Path::to_path_buf);
    }
    None
}

fn string_field(value: &Value, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("missing string field `{field}`"))
}

fn crate_name(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        let valid = ch == '_' || ch.is_ascii_alphanumeric();
        let ch = ch.to_ascii_lowercase();
        if valid && !(index == 0 && ch.is_ascii_digit()) {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "cpui_dev_module".to_owned()
    } else {
        out
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn toml_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn rust_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::ShimPaths;

    #[test]
    fn default_module_names_use_the_cpui_dev_prefix() {
        assert_eq!(generated_name("gallery"), "cpui-dev-gallery");
        assert_eq!(generated_name("my-app"), "cpui-dev-my-app");
        assert_eq!(generated_name("cpui-dev-demo"), "cpui-dev-demo");
    }

    #[test]
    fn generated_library_names_are_valid_cargo_names() {
        assert_eq!(crate_name("cpui-dev-gallery"), "cpui_dev_gallery");
    }

    #[test]
    fn source_scan_finds_crates_and_path_modules() {
        let text = r#"
            use cpui_desktop::{Tray, TrayEvent};
            use serde::Serialize;
            mod local;
            fn main() {
                let _ = cpui::Options::new("x");
                let _ = std::time::Duration::from_secs(1);
            }
        "#;
        let mut crates = BTreeSet::new();
        scan_crates(text, &mut crates);
        assert!(crates.contains("cpui_desktop"));
        assert!(crates.contains("serde"));
        assert!(crates.contains("cpui"));
        assert!(!crates.contains("std"));
        assert!(!crates.contains("fn"));
    }

    #[test]
    fn declared_path_dependencies_render_with_features() {
        let entry: Value = serde_json::json!({
            "name": "cpui-desktop",
            "rename": null,
            "req": "^0.3.0",
            "path": "C:\\work\\cpui-desktop",
            "uses_default_features": false,
            "features": ["tray", "shortcuts"]
        });
        let (key, line) = dependency_line(&entry).expect("line");
        assert_eq!(key, "cpui-desktop");
        assert!(line.contains("path = \"C:/work/cpui-desktop\""));
        assert!(line.contains("default-features = false"));
        assert!(line.contains("features = [\"tray\", \"shortcuts\"]"));
    }

    #[test]
    fn syncing_shim_refreshes_edits_and_drops_deleted_files() {
        let root = std::env::temp_dir().join(format!(
            "cpui-dev-shim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let src_dir = root.join("src");
        std::fs::create_dir_all(&src_dir).expect("create source dir");
        let entry = src_dir.join("main.rs");
        let helper = src_dir.join("helper.rs");
        let added = src_dir.join("added.rs");
        std::fs::write(&entry, "mod helper;\nfn main() {}\n").expect("write entry");
        std::fs::write(&helper, "pub fn value() -> u32 { 1 }\n").expect("write helper");
        let paths = ShimPaths {
            root_dir: std::fs::canonicalize(&src_dir).expect("canonical source dir"),
            entry: std::fs::canonicalize(&entry).expect("canonical entry"),
            include_dir: root.join("shim/include"),
            lib_rs: root.join("shim/lib.rs"),
        };
        sync_shim(&paths).expect("initial sync");
        assert_eq!(
            std::fs::read(paths.include_dir.join("helper.rs")).expect("copied helper"),
            b"pub fn value() -> u32 { 1 }\n"
        );
        assert_eq!(
            std::fs::read(paths.include_dir.join("main.rs")).expect("copied entry"),
            b"mod helper;\nfn main() {}\n"
        );

        std::fs::write(&helper, "pub fn value() -> u32 { 2 }\n").expect("edit helper");
        std::fs::write(&entry, "mod helper;\nmod added;\nfn main() {}\n").expect("edit entry");
        std::fs::write(&added, "pub fn extra() -> u32 { 3 }\n").expect("write added");
        std::fs::write(paths.include_dir.join("stale.rs"), "stale").expect("write stale");
        sync_shim(&paths).expect("second sync");
        assert_eq!(
            std::fs::read(paths.include_dir.join("helper.rs")).expect("updated helper"),
            b"pub fn value() -> u32 { 2 }\n"
        );
        assert!(paths.include_dir.join("added.rs").is_file());
        assert!(!paths.include_dir.join("stale.rs").exists());
        assert!(std::fs::read_to_string(&paths.lib_rs).expect("lib").contains("include/main.rs"));
        let _ = std::fs::remove_dir_all(root);
    }
}
