use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

use radstudio::msbuild::consts::EXT_DPROJ;
const EXT_DELPHILSP_JSON: &str = "delphilsp.json";

#[derive(Serialize)]
pub struct Settings {
    pub delphi_version: String,
    pub project_delphilsp_file: Option<PathBuf>,
    pub project_file: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LspSettings {
    #[serde(default)]
    delphi_version: String,
    #[serde(default)]
    settings_file: String,
}

impl LspSettings {
    fn settings_file(&self) -> PathBuf {
        match url::Url::parse(&self.settings_file) {
            Ok(url) if let Ok(p) = url.to_file_path() => p,
            _ => PathBuf::from(&self.settings_file),
        }
    }
}

#[derive(Debug, Clone, clap::ValueEnum)]
pub enum Editor {
    Zed,
}

fn read_json_file(path: &Path) -> radstudio::Result<serde_json::Value> {
    if !path.is_file() {
        return Ok(json!({}));
    }
    let text = std::fs::read_to_string(path)?;
    let value = serde_json_lenient::from_str(&text)?;
    Ok(value)
}

pub struct Workspace {
    dir: PathBuf,
    editor: Option<Editor>,
}

impl Workspace {
    pub fn new(dir: Option<PathBuf>, editor: Option<Editor>) -> radstudio::Result<Self> {
        let dir = dir.map_or_else(std::env::current_dir, Ok)?;
        Ok(Self { dir, editor })
    }

    fn lsp_settings(&self) -> radstudio::Result<LspSettings> {
        let (file_user, file_workspace) = match self.editor {
            Some(Editor::Zed) => ("Zed/settings.json", ".zed/settings.json"),
            None => return Ok(Default::default()),
        };
        let path_user = dirs::data_dir().unwrap_or_default().join(file_user);
        let path_workspace = self.dir.join(file_workspace);

        const POINTER: &str = "/lsp/delphilsp/settings";
        let mut settings_user = read_json_file(&path_user)?;
        let mut settings_workspace = read_json_file(&path_workspace)?;

        let mut settings = settings_user
            .pointer_mut(POINTER)
            .map(serde_json::Value::take)
            .unwrap_or_else(|| json!({}));
        let settings_workspace = settings_workspace
            .pointer_mut(POINTER)
            .map(serde_json::Value::take)
            .unwrap_or_else(|| json!({}));
        json_patch::merge(&mut settings, &settings_workspace);

        let settings: LspSettings = serde_json::from_value(settings)?;
        Ok(settings)
    }

    fn find_project(&self, ext: &str) -> std::io::Result<Option<PathBuf>> {
        if let Some(dir_name) = self.dir.file_name() {
            let mut path = self.dir.join(dir_name);
            path.add_extension(ext);
            if path.is_file() {
                return Ok(Some(path));
            }
        }

        let suffix = format!(".{}", ext.to_ascii_lowercase());
        let first = std::fs::read_dir(&self.dir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().ends_with(&suffix))
                    && p.is_file()
            });

        Ok(first)
    }

    pub fn delphi_version(&self) -> radstudio::Result<String> {
        Ok(self.lsp_settings()?.delphi_version)
    }

    pub fn settings(&self) -> radstudio::Result<Settings> {
        let lsp_settings = self.lsp_settings()?;
        let settings_file = lsp_settings.settings_file();
        let project_delphilsp_file = if settings_file.is_empty() {
            self.find_project(EXT_DELPHILSP_JSON)?
        } else {
            Some(settings_file)
        };

        let project_file = match &project_delphilsp_file {
            Some(p) => Some(p.with_extension("").with_extension(EXT_DPROJ)),
            None => self.find_project(EXT_DPROJ)?,
        };

        Ok(Settings {
            delphi_version: lsp_settings.delphi_version,
            project_delphilsp_file,
            project_file,
        })
    }
}
