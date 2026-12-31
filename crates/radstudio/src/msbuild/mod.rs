use crate::{Architecture, Platform};
use std::{
    collections::BTreeMap,
    fmt::Display,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};
use tempfile::NamedTempFile;
use unicase::Ascii;

mod patcher;
pub use patcher::*;

mod generator;
pub use generator::*;

pub mod consts {
    pub const EXT_GROUPPROJ: &str = "groupproj";
    pub const EXT_DPROJ: &str = "dproj";
    pub const EXT_CBPROJ: &str = "cbproj";

    pub const PROPERTY_GROUP: &str = "PropertyGroup";
    pub const PROPERTY_GROUP_BASE_CONDITION: &str = "'$(Base)'!=''";
    pub const CONDITION: &str = "Condition";

    pub const ITEM_GROUP: &str = "ItemGroup";
    pub const PROJECTS: &str = "Projects";
    pub const INCLUDE: &str = "Include";

    pub const TARGET: &str = "Target";
    pub const NAME: &str = "Name";
    pub const MSBUILD: &str = "MSBuild";
    pub const CALL_TARGET: &str = "CallTarget";
    pub const TARGETS: &str = "Targets";
    pub const BUILD: &str = "Build";

    pub const CONFIG: &str = "Config";
    pub const PLATFORM: &str = "Platform";

    pub const DCC_USE_MSBUILD_EXTERNALLY: &str = "DCC_UseMSBuildExternally";
    pub const DCC_PREFERRED_TOOL_ARCHITECTURE: &str = "DCC_PreferredToolArchitecture";

    pub const VERINFO_INCLUDE_VERINFO: &str = "VerInfo_IncludeVerInfo";
    pub const VERINFO_KEYS: &str = "VerInfo_Keys";

    pub const PRE_BUILD_EVENT: &str = "PreBuildEvent";
    pub const POST_BUILD_EVENT: &str = "PostBuildEvent";
}
use consts::*;

#[derive(Debug, Clone, clap::Args)]
pub struct Options {
    /// Specify project file
    pub file: Option<PathBuf>,

    /// Compile the project using an incremental build (Make) rather than a full rebuild.
    ///
    /// Only files changed since the last build, and files that depend on them, are compiled.
    #[arg(long)]
    pub make: bool,

    /// Run the application after a successful build
    #[arg(long)]
    pub run: bool,

    /// Specify the configuration name (e.g., Debug or Release).
    ///
    /// If omitted, the default configuration defined in the project file is used.
    #[arg(short, long)]
    pub config: Option<String>,

    /// Defines whether to use 32-bit or 64-bit command-line tools and compilers
    #[arg(short = 't', long, aliases = ["pta", "tool", "tools", "toolarch", "tool-arch"], value_name = "ARCH", ignore_case = true)]
    pub preferred_tool_architecture: Option<Architecture>,

    #[command(flatten)]
    pub version_info: VersionInfo,

    #[arg(skip)]
    pub no_logo: bool,
}

#[derive(Debug, Clone, clap::Args, serde::Serialize)]
#[command(
    rename_all = "PascalCase",
    next_help_heading = "Include Version Information"
)]
#[serde(rename_all = "PascalCase")]
pub struct VersionInfo {
    /// Company that produced the file — for example, Microsoft Corporation
    #[arg(long)]
    company_name: Option<String>,
    /// File description to be presented to users
    #[arg(long)]
    file_description: Option<String>,
    /// Version number of the file — for example, 3.10 or 5.00.RC2
    #[arg(long)]
    file_version: Option<String>,
    /// Internal name of the file, if one exists
    #[arg(long)]
    internal_name: Option<String>,
    /// Copyright notices that apply to the file
    #[arg(long)]
    legal_copyright: Option<String>,
    /// Trademarks and registered trademarks that apply to the file
    #[arg(long)]
    legal_trademarks: Option<String>,
    /// Original name of the file, not including a path
    #[arg(long)]
    original_filename: Option<String>,
    /// Name of the product with which the file is distributed
    #[arg(long)]
    product_name: Option<String>,
    /// Version of the product with which the file is distributed — for example, 3.10 or 5.00.RC2
    #[arg(long)]
    product_version: Option<String>,
    /// Additional information that should be displayed for diagnostic purposes
    #[arg(long)]
    comments: Option<String>,
    /// Specify version information in the format "key1=value1;key2=value2;..."
    ///
    /// Values specified by individual options with the same names override those specified here.
    #[arg(long = "VersionInfo")]
    #[serde(skip)]
    raw: Option<String>,
}

impl Display for VersionInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut map = BTreeMap::new();
        if let Ok(serde_json::Value::Object(obj)) = serde_json::to_value(self) {
            for (k, v) in obj {
                if let serde_json::Value::String(s) = v {
                    map.insert(Ascii::new(k), s);
                }
            }
        };
        if let Some(raw) = &self.raw {
            for (k, v) in raw.split(';').filter_map(|s| s.split_once('=')) {
                map.entry(Ascii::new(k.trim().to_owned()))
                    .or_insert(v.trim().to_owned());
            }
        }

        for (i, (k, v)) in map.iter().enumerate() {
            if i > 0 {
                write!(f, ";")?;
            }
            write!(f, "{k}={v}")?;
        }
        Ok(())
    }
}

pub fn parse_exe_path(build_log: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let cmd = build_log.lines().rev().find(|l| l.contains(" -TX.exe "))?;
    let args = winsplit::split(cmd);

    let output_dir = args
        .iter()
        .find_map(|s| s.strip_prefix("-E"))
        .unwrap_or_default();

    let file_name = Path::new(args.last()?).with_extension("exe");

    let path = match base_dir {
        Some(dir) => dir.join(output_dir).join(file_name),
        None => Path::new(output_dir).join(file_name),
    };

    Some(path)
}

pub trait Execute {
    fn build(
        &self,
        platform: &Option<Platform>,
        options: &Options,
    ) -> crate::Result<(ExitStatus, String)>;

    fn execute(&self, platform: &Option<Platform>, options: &Options) -> crate::Result<ExitStatus> {
        let (status, log) = self.build(platform, options)?;
        if status.success()
            && options.run
            && let Some(exe) = parse_exe_path(&log, options.file.as_deref().and_then(Path::parent))
        {
            return Ok(Command::new(exe).status()?);
        }
        Ok(status)
    }
}

pub struct MsBuild {
    rsvars_bat: PathBuf,
}

impl MsBuild {
    pub(crate) fn new(rsvars_bat: PathBuf) -> Self {
        Self { rsvars_bat }
    }
}

impl Execute for MsBuild {
    fn build(
        &self,
        platform: &Option<Platform>,
        options: &Options,
    ) -> crate::Result<(ExitStatus, String)> {
        let log = NamedTempFile::new()?.into_temp_path();
        let mut args = vec![
            format!("/t:{}", if options.make { "Make" } else { "Build" }),
            format!(
                r#"/fileLoggerParameters:LogFile="{}";Verbosity=normal;Encoding=UTF-8"#,
                log.display()
            ),
        ];
        if let Some(file) = &options.file {
            args.push(format!("\"{}\"", file.display()));
        }
        if let Some(config) = &options.config {
            args.push(format!("/p:{CONFIG}={config}"));
        }
        if let Some(platform) = platform {
            args.push(format!("/p:{PLATFORM}={platform}"));
        }
        if let Some(arch) = &options.preferred_tool_architecture {
            args.push(format!("/p:{DCC_PREFERRED_TOOL_ARCHITECTURE}={arch}"));
        }
        let version_info = options.version_info.to_string();
        if !version_info.is_empty() {
            args.push(format!("/p:{VERINFO_INCLUDE_VERINFO}=true"));
            args.push(format!("/p:{VERINFO_KEYS}=\"{version_info}\""));
        }

        if options.no_logo {
            args.push("/nologo".to_string());
        }

        let cmd_arg = format!(
            "\"{}\" && MSBuild.exe {}",
            self.rsvars_bat.display(),
            args.join(" ")
        );

        let status = Command::new("cmd.exe")
            .arg("/C")
            .raw_arg(format!("\" {cmd_arg} \""))
            .status()?;

        Ok((status, std::fs::read_to_string(log)?))
    }
}
