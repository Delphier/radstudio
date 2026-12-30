use crate::Platform;
use std::{
    fmt::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};
use tempfile::NamedTempFile;

pub struct Bds {
    path: PathBuf,
}

impl Bds {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn build(
        &self,
        file: impl AsRef<Path>,
        make: bool,
        no_splash: bool,
    ) -> crate::Result<(ExitStatus, String)> {
        let output = NamedTempFile::new()?.into_temp_path();
        let mut cmd = Command::new(&self.path);
        cmd.arg(file.as_ref())
            .arg(if make { "-m" } else { "-b" })
            .raw_arg(format!(r#"-o"{}""#, output.display()));
        if no_splash {
            cmd.arg("-ns");
        };

        println!("Starting bds.exe and building...");
        let status = cmd.status()?;

        let raw = std::fs::read_to_string(output)?;
        let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
        const INDENT: &str = "  ";
        let mut indents = String::new();
        let mut log = String::new();
        for line in raw.lines() {
            if let Some(s) = line.strip_prefix(INDENT) {
                indents.push_str(s);
            } else {
                if !indents.is_empty() {
                    println!("{indents}");
                    writeln!(log, "{indents}")?;
                    indents.clear();
                }
                println!("\x1b[36m{line}\x1b[0m");
                writeln!(log, "{line}")?;
            }
        }

        Ok((status, log))
    }
}

impl crate::msbuild::Execute for Bds {
    fn build(
        &self,
        platform: &Option<Platform>,
        options: &crate::msbuild::Options,
    ) -> crate::Result<(ExitStatus, String)> {
        let file = crate::msbuild::FileInfo::from(&options.file);
        let temps = crate::msbuild::patch_project_file(&file, platform, options)?;
        let input: &Path = match &temps {
            Some(temps) => &temps[0],
            None => &options.file,
        };
        self.build(input, options.make, options.no_logo)
    }
}
