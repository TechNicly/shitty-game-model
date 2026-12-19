//! The library: games (`library/games/*.game`) and maps (`library/maps/*.txt`) the game model
//! learns from. Add a file, retrain, and the model changes.

use std::path::{Path, PathBuf};

use crate::lang::{parse_text, Game};
use crate::maze::Map;

#[derive(Default)]
pub struct Library {
    pub dir: PathBuf,
    /// (file name without extension, game).
    pub games: Vec<(String, Game)>,
    pub maps: Vec<(String, Map)>,
    /// Training-only games (`library/corpus/*.game`), translated from public game collections.
    /// The game model learns from them; nothing offers them as games to play.
    pub corpus: Vec<(String, Game)>,
    /// Corpus files that didn't read. Kept apart: a rough translation isn't a library error.
    pub corpus_errors: Vec<String>,
    /// Files that didn't read, with why.
    pub errors: Vec<String>,
}

/// Finds the `library` folder: next to the program or in a folder above it, or above the
/// current folder.
pub fn find_dir() -> Option<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    for s in starts {
        for dir in s.ancestors() {
            let lib = dir.join("library");
            if lib.join("games").is_dir() {
                return Some(lib);
            }
        }
    }
    None
}

impl Library {
    /// Reads every game and map under `dir`.
    pub fn load(dir: &Path) -> Self {
        let mut lib = Library {
            dir: dir.to_path_buf(),
            ..Default::default()
        };
        for (path, text) in files(&dir.join("games"), "game") {
            let stem = stem(&path);
            match parse_text(&text) {
                Ok(g) => lib.games.push((stem, g)),
                Err(e) => lib.errors.push(format!("{}: {e}", path.display())),
            }
        }
        for (path, text) in files(&dir.join("corpus"), "game") {
            match parse_text(&text) {
                Ok(g) => lib.corpus.push((stem(&path), g)),
                Err(e) => lib.corpus_errors.push(format!("{}: {e}", path.display())),
            }
        }
        for (path, text) in files(&dir.join("maps"), "txt") {
            match Map::parse(&text) {
                Some(m) => lib.maps.push((stem(&path), m)),
                None => lib.errors.push(format!("{}: not a map", path.display())),
            }
        }
        lib
    }

    /// The map a game asks for by name, else one whose name shares a tag with the game.
    pub fn map_for(&self, game: &Game) -> Option<Map> {
        if let Some(name) = &game.map {
            if let Some((_, m)) = self.maps.iter().find(|(n, _)| n == name) {
                return Some(m.clone());
            }
        }
        self.maps
            .iter()
            .find(|(n, _)| game.tags.iter().any(|t| n.contains(t.as_str())))
            .map(|(_, m)| m.clone())
    }

    /// Saves a game as a new library file and returns its path.
    pub fn save(&mut self, game: &Game) -> std::io::Result<PathBuf> {
        let dir = self.dir.join("games");
        std::fs::create_dir_all(&dir)?;
        let base: String = game
            .title
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("-");
        let base = if base.is_empty() { "game".into() } else { base };
        let mut path = dir.join(format!("{base}.game"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{base}-{n}.game"));
            n += 1;
        }
        std::fs::write(&path, game.to_text())?;
        self.games.push((stem(&path), game.clone()));
        Ok(path)
    }
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn files(dir: &Path, ext: &str) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .filter_map(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
