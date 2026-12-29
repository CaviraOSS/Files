use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::env;
use std::path::Path;
use std::process::Command;

const CATALOG_JSON: &str = include_str!("../../app/config/plugins.json");

#[derive(Debug, Deserialize)]
struct PluginProviderSpec {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    bins: Vec<String>,
    #[serde(default)]
    paths: Vec<String>,
    packages: HashMap<String, Option<String>>,
}

#[derive(Debug, Deserialize)]
struct PluginSpec {
    id: String,
    name: String,
    feature: String,
    description: String,
    #[serde(default)]
    bins: Vec<String>,
    #[serde(default)]
    paths: Vec<String>,
    packages: HashMap<String, Option<String>>,
    #[serde(default)]
    providers: Vec<PluginProviderSpec>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ManagerInfo {
    id: &'static str,
    label: &'static str,
    os: &'static str,
    detected: bool,
}

struct ManagerDef {
    id: &'static str,
    label: &'static str,
    os: &'static str,
    bin: &'static str,
    prefix: &'static str,
    sudo: bool,
}

const MANAGERS: &[ManagerDef] = &[
    ManagerDef { id: "pacman", label: "pacman (Arch)", os: "linux", bin: "pacman", prefix: "sudo pacman -S --needed", sudo: true },
    ManagerDef { id: "apt", label: "apt (Debian / Ubuntu)", os: "linux", bin: "apt-get", prefix: "sudo apt install -y", sudo: true },
    ManagerDef { id: "dnf", label: "dnf (Fedora / RHEL)", os: "linux", bin: "dnf", prefix: "sudo dnf install -y", sudo: true },
    ManagerDef { id: "zypper", label: "zypper (openSUSE)", os: "linux", bin: "zypper", prefix: "sudo zypper install -y", sudo: true },
    ManagerDef { id: "apk", label: "apk (Alpine)", os: "linux", bin: "apk", prefix: "sudo apk add", sudo: true },
    ManagerDef { id: "xbps", label: "xbps (Void)", os: "linux", bin: "xbps-install", prefix: "sudo xbps-install -Sy", sudo: true },
    ManagerDef { id: "emerge", label: "emerge (Gentoo)", os: "linux", bin: "emerge", prefix: "sudo emerge", sudo: true },
    ManagerDef { id: "nix", label: "nix-env (Nix)", os: "linux", bin: "nix-env", prefix: "nix-env -iA", sudo: false },
    ManagerDef { id: "brew", label: "Homebrew (macOS / Linux)", os: "macos", bin: "brew", prefix: "brew install", sudo: false },
    ManagerDef { id: "winget", label: "winget (Windows)", os: "windows", bin: "winget", prefix: "winget install -e --id", sudo: false },
    ManagerDef { id: "choco", label: "Chocolatey (Windows)", os: "windows", bin: "choco", prefix: "choco install -y", sudo: false },
    ManagerDef { id: "scoop", label: "Scoop (Windows)", os: "windows", bin: "scoop", prefix: "scoop install", sudo: false },
];

fn find_bin(name: &str) -> Option<String> {
    let mut dirs: Vec<std::path::PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).collect())
        .unwrap_or_default();
    if cfg!(not(target_os = "windows")) {
        for extra in ["/usr/sbin", "/sbin", "/usr/local/bin", "/usr/bin"] {
            let p = Path::new(extra).to_path_buf();
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    let exts: &[&str] = if cfg!(target_os = "windows") { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
    for dir in dirs {
        for ext in exts {
            let cand = dir.join(format!("{}{}", name, ext));
            if cand.is_file() {
                return Some(cand.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn find_paths_presence(bins: &[String], paths: &[String]) -> Option<String> {
    for b in bins {
        if let Some(p) = find_bin(b) {
            return Some(p);
        }
    }
    for p in paths {
        if Path::new(p).exists() {
            return Some(p.clone());
        }
    }
    None
}

fn find_plugin_presence(spec: &PluginSpec) -> Option<String> {
    find_paths_presence(&spec.bins, &spec.paths)
}

fn format_cmd(mgr: &ManagerDef, pkg: &str) -> String {
    if mgr.id == "nix" {
        let args = pkg
            .split_whitespace()
            .map(|p| format!("nixpkgs.{}", p))
            .collect::<Vec<_>>()
            .join(" ");
        return format!("{} {}", mgr.prefix, args);
    }
    format!("{} {}", mgr.prefix, pkg)
}

fn host_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

fn build_install_args(mgr: &ManagerDef, pkg: &str) -> Vec<String> {
    let pkgs: Vec<String> = pkg.split_whitespace().map(|s| s.to_string()).collect();
    let mut args = match mgr.id {
        "pacman" => vec!["-S", "--needed", "--noconfirm"],
        "apt" => vec!["install", "-y"],
        "dnf" | "zypper" | "choco" => vec!["install", "-y"],
        "apk" => vec!["add"],
        "xbps" => vec!["-Sy"],
        "emerge" => vec![],
        "nix" => {
            let mut v = vec!["-iA".to_string()];
            for p in pkgs {
                v.push(format!("nixpkgs.{}", p));
            }
            return v;
        }
        "brew" | "scoop" => vec!["install"],
        "winget" => {
            let mut v = vec!["install", "-e", "--id"];
            v.extend(pkgs.iter().map(|s| s.as_str()));
            let mut out: Vec<String> = v.into_iter().map(String::from).collect();
            out.push("--accept-package-agreements".into());
            out.push("--accept-source-agreements".into());
            return out;
        }
        _ => vec![],
    }
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    args.extend(pkgs);
    args
}
pub async fn packages_list() -> Result<Value, String> {
    let specs: Vec<PluginSpec> =
        serde_json::from_str(CATALOG_JSON).map_err(|e| format!("Invalid plugin catalog: {}", e))?;

    let mut managers = Vec::with_capacity(MANAGERS.len());
    let mut detected_ids: Vec<&'static str> = Vec::new();
    for m in MANAGERS {
        let det = find_bin(m.bin).is_some();
        if det {
            detected_ids.push(m.id);
        }
        managers.push(ManagerInfo { id: m.id, label: m.label, os: m.os, detected: det });
    }
    let os_name = host_os();
    let detected_mgr = detected_ids
        .iter()
        .copied()
        .find(|id| MANAGERS.iter().find(|m| m.id == *id).map(|m| m.os == os_name).unwrap_or(false))
        .or_else(|| detected_ids.first().copied())
        .unwrap_or(match os_name {
            "windows" => "winget",
            "macos" => "brew",
            _ => "pacman",
        });

    let mut plugins = Vec::with_capacity(specs.len());
    for spec in specs {
        let mut providers_out = Vec::with_capacity(spec.providers.len());
        let mut any_provider_found: Option<String> = None;
        for prov in &spec.providers {
            let pfound = find_paths_presence(&prov.bins, &prov.paths);
            if any_provider_found.is_none() && pfound.is_some() {
                any_provider_found = pfound.clone();
            }
            let mut pcommands = serde_json::Map::new();
            for m in MANAGERS {
                if let Some(Some(pkg)) = prov.packages.get(m.id) {
                    pcommands.insert(m.id.into(), json!(format_cmd(m, pkg)));
                }
            }
            providers_out.push(json!({
                "id": prov.id,
                "name": prov.name,
                "description": prov.description,
                "bins": prov.bins,
                "installed": pfound.is_some(),
                "foundPath": pfound,
                "packages": prov.packages,
                "commands": pcommands,
                "defaultPackage": prov.packages.get(detected_mgr).and_then(|v| v.clone()),
                "defaultCommand": pcommands.get(detected_mgr).and_then(|v| v.as_str()),
            }));
        }
        let found = any_provider_found.or_else(|| find_plugin_presence(&spec));
        let mut commands = serde_json::Map::new();
        for m in MANAGERS {
            if let Some(Some(pkg)) = spec.packages.get(m.id) {
                commands.insert(m.id.into(), json!(format_cmd(m, pkg)));
            }
        }
        let native_builtin = matches!(os_name, "windows") && matches!(spec.id.as_str(), "ntfs-3g" | "mtp");
        plugins.push(json!({
            "id": spec.id,
            "name": spec.name,
            "feature": spec.feature,
            "description": spec.description,
            "bins": spec.bins,
            "installed": found.is_some() || native_builtin,
            "foundPath": found,
            "nativeBuiltin": native_builtin,
            "packages": spec.packages,
            "commands": commands,
            "providers": providers_out,
            "defaultManager": detected_mgr,
            "defaultPackage": spec.packages.get(detected_mgr).and_then(|v| v.clone()),
            "defaultCommand": commands.get(detected_mgr).and_then(|v| v.as_str()),
        }));
    }

    Ok(json!({
        "os": os_name,
        "detectedManager": detected_mgr,
        "managers": managers,
        "plugins": plugins,
    }))
}
pub async fn packages_install(id: String, manager: Option<String>) -> Result<Value, String> {
    let specs: Vec<PluginSpec> =
        serde_json::from_str(CATALOG_JSON).map_err(|e| format!("Invalid plugin catalog: {}", e))?;
    let mut target_name = String::new();
    let mut target_packages: Option<HashMap<String, Option<String>>> = None;
    for s in specs {
        if s.id == id {
            target_name = s.name;
            target_packages = Some(s.packages);
            break;
        }
        if let Some(p) = s.providers.into_iter().find(|p| p.id == id) {
            target_name = p.name;
            target_packages = Some(p.packages);
            break;
        }
    }
    let packages = target_packages.ok_or_else(|| format!("Unknown plugin: {}", id))?;

    let mgr_id = manager
        .filter(|s| !s.trim().is_empty())
        .or_else(|| MANAGERS.iter().find(|m| find_bin(m.bin).is_some()).map(|m| m.id.to_string()))
        .ok_or_else(|| "No supported package manager found on this system".to_string())?;

    let mgr = MANAGERS
        .iter()
        .find(|m| m.id == mgr_id)
        .ok_or_else(|| format!("Unsupported package manager: {}", mgr_id))?;

    let mgr_bin = find_bin(mgr.bin)
        .ok_or_else(|| format!("{} is not installed on this system", mgr.label))?;

    let pkg = packages
        .get(mgr.id)
        .and_then(|v| v.as_ref())
        .ok_or_else(|| format!("{} is not mapped for {}", target_name, mgr.label))?;

    let args = build_install_args(mgr, pkg);
    let output = tokio::task::spawn_blocking(move || {
        if mgr.sudo && cfg!(not(target_os = "windows")) {
            let pkexec = find_bin("pkexec")
                .ok_or_else(|| "pkexec is unavailable; run the install command in a terminal".to_string())?;
            Command::new(pkexec)
                .arg(&mgr_bin)
                .args(&args)
                .output()
                .map_err(|e| e.to_string())
        } else {
            Command::new(&mgr_bin)
                .args(&args)
                .output()
                .map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let code = output.status.code().unwrap_or(-1);
        let msg = if stderr.is_empty() && code == 126 {
            "Authorization cancelled".to_string()
        } else if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("Installer exited with status {}", code)
        };
        return Err(msg);
    }

    Ok(json!({
        "ok": true,
        "id": id,
        "manager": mgr.id,
        "package": pkg,
        "output": if stdout.is_empty() { stderr } else { stdout },
    }))
}
