#![allow(dead_code)]

use soll_core::vfs::MemoryFs;
use soll_pytest_config::{PytestProjects, SysPathPart};
use std::path::Path;

pub fn projects(files: &[(&str, &str)]) -> PytestProjects {
    let mut fs = MemoryFs::new();
    let mut tracked = Vec::new();
    for (path, content) in files {
        fs.add_file(path, content);
        tracked.push(path.to_string());
    }
    PytestProjects::discover(&fs, Path::new(""), &tracked)
}

pub fn ini(body: &str) -> PytestProjects {
    projects(&[("pytest.ini", &format!("[pytest]\n{body}"))])
}

pub fn ini_with_files(body: &str, tracked: &[&str]) -> PytestProjects {
    let config = format!("[pytest]\n{body}");
    let mut files: Vec<(&str, &str)> = vec![("pytest.ini", config.as_str())];
    files.extend(tracked.iter().map(|path| (*path, "")));
    projects(&files)
}

pub fn sys_path_directories(projects: &PytestProjects, path: &str) -> Vec<String> {
    projects
        .sys_path_parts(path)
        .into_iter()
        .flat_map(|part| match part {
            SysPathPart::Own(directories) => directories,
            SysPathPart::Session { basedirs, .. } => basedirs.iter().cloned().collect(),
        })
        .collect()
}
