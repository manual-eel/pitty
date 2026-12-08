use std::path::{Path, PathBuf};

use fff_search::{
    FilePickerOptions, FuzzySearchOptions, PaginationArgs, QueryParser, SharedFilePicker,
    SharedFrecency, file_picker::FilePicker,
};
use gpui::SharedString;

const SEARCH_LIMIT: usize = 1000;

#[derive(Clone)]
pub struct RepoIndex {
    root: PathBuf,
    picker: Option<SharedFilePicker>,
}

impl RepoIndex {
    pub fn start(root: PathBuf) -> Self {
        let picker = SharedFilePicker::default();
        let started = FilePicker::new_with_shared_state(
            picker.clone(),
            SharedFrecency::default(),
            FilePickerOptions {
                base_path: root.to_string_lossy().into_owned(),
                ..Default::default()
            },
        );
        if let Err(error) = &started {
            eprintln!("pitty: could not index {}: {error}", root.display());
        }
        Self {
            root,
            picker: started.is_ok().then_some(picker),
        }
    }

    pub fn directory_for(&self, name: &str) -> Option<PathBuf> {
        let directory = self.root.join(name);
        (top_level(name).is_some() && directory.is_dir()).then_some(directory)
    }

    pub fn display_path(&self, name: &str) -> String {
        let path = self.root.join(name);
        match std::env::home_dir()
            .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        {
            Some(relative) => format!("~/{}", relative.display()),
            None => path.display().to_string(),
        }
    }

    pub fn search(&self, query: &str) -> Vec<SharedString> {
        let Some(picker) = &self.picker else {
            return Vec::new();
        };
        let Ok(guard) = picker.read() else {
            return Vec::new();
        };
        let Some(picker) = guard.as_ref() else {
            return Vec::new();
        };

        let query = query.trim();
        if query.is_empty() {
            let mut names: Vec<SharedString> = picker
                .get_dirs()
                .iter()
                .filter(|dir| !dir.is_deleted())
                .filter_map(|dir| top_level(&dir.relative_path(picker)).map(SharedString::from))
                .collect();
            names.sort();
            return names;
        }

        let parser = QueryParser::default();
        let parsed = parser.parse(query);
        picker
            .fuzzy_search_directories(
                &parsed,
                FuzzySearchOptions {
                    pagination: PaginationArgs {
                        offset: 0,
                        limit: SEARCH_LIMIT,
                    },
                    ..Default::default()
                },
            )
            .items
            .into_iter()
            .filter_map(|dir| top_level(&dir.relative_path(picker)).map(SharedString::from))
            .collect()
    }
}

fn top_level(relative: &str) -> Option<String> {
    let name = relative.trim_end_matches(std::path::is_separator);
    (!name.is_empty() && !name.contains(std::path::is_separator)).then(|| name.to_string())
}
