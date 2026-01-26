//! Module system for Lovelace.
//!
//! Provides file-based module loading and import resolution.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::hir::{DefId, HirProgram};

/// Error type for module loading.
#[derive(Debug)]
pub enum ModuleError {
    /// File not found.
    NotFound(PathBuf),
    /// Circular import detected.
    CircularImport(Vec<PathBuf>),
    /// Parse error in module.
    ParseError(String),
    /// Resolution error in module.
    ResolveError(String),
    /// IO error.
    IoError(std::io::Error),
}

impl std::fmt::Display for ModuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModuleError::NotFound(path) => write!(f, "module not found: {}", path.display()),
            ModuleError::CircularImport(stack) => {
                write!(f, "circular import detected: ")?;
                for (i, path) in stack.iter().enumerate() {
                    if i > 0 {
                        write!(f, " -> ")?;
                    }
                    write!(f, "{}", path.display())?;
                }
                Ok(())
            }
            ModuleError::ParseError(e) => write!(f, "parse error: {}", e),
            ModuleError::ResolveError(e) => write!(f, "resolve error: {}", e),
            ModuleError::IoError(e) => write!(f, "IO error: {}", e),
        }
    }
}

impl std::error::Error for ModuleError {}

impl From<std::io::Error> for ModuleError {
    fn from(e: std::io::Error) -> Self {
        ModuleError::IoError(e)
    }
}

/// A loaded module entry.
pub struct ModuleEntry {
    /// The lowered HIR program for this module.
    pub hir: HirProgram,
    /// Map of exported names to their definition IDs.
    pub exports: HashMap<String, DefId>,
    /// The canonical path of this module.
    pub path: PathBuf,
}

/// Module loader with caching and cycle detection.
pub struct ModuleLoader {
    /// Cache of loaded modules by canonical path.
    cache: HashMap<PathBuf, ModuleEntry>,
    /// Base path for relative imports.
    base_path: PathBuf,
    /// Stack of modules currently being loaded (for cycle detection).
    loading_stack: Vec<PathBuf>,
}

impl ModuleLoader {
    /// Create a new module loader with the given base path.
    pub fn new(base_path: PathBuf) -> Self {
        Self {
            cache: HashMap::new(),
            base_path,
            loading_stack: Vec::new(),
        }
    }

    /// Get the base path.
    pub fn base_path(&self) -> &Path {
        &self.base_path
    }

    /// Load a module from the given import path.
    ///
    /// The import path is relative to the base path and should not include
    /// the `.lace` extension.
    pub fn load(&mut self, import_path: &str) -> Result<&ModuleEntry, ModuleError> {
        let resolved_path = self.resolve_path(import_path);

        // Check if already loaded
        if self.cache.contains_key(&resolved_path) {
            return Ok(self.cache.get(&resolved_path).unwrap());
        }

        // Check for circular imports
        if self.loading_stack.contains(&resolved_path) {
            let mut cycle = self.loading_stack.clone();
            cycle.push(resolved_path);
            return Err(ModuleError::CircularImport(cycle));
        }

        // Mark as loading
        self.loading_stack.push(resolved_path.clone());

        // Actually load the module
        let entry = self.load_module_file(&resolved_path)?;

        // Mark as loaded
        self.loading_stack.pop();
        self.cache.insert(resolved_path.clone(), entry);

        Ok(self.cache.get(&resolved_path).unwrap())
    }

    /// Resolve an import path to an absolute filesystem path.
    fn resolve_path(&self, import_path: &str) -> PathBuf {
        let mut path = self.base_path.clone();

        // Handle relative paths starting with "./" or "../"
        if import_path.starts_with("./") || import_path.starts_with("../") {
            path.push(import_path);
        } else {
            // Treat as relative to base path
            path.push(import_path);
        }

        // Add .lace extension if not present
        if path.extension().map_or(true, |ext| ext != "lace") {
            path.set_extension("lace");
        }

        // Normalize the path
        if let Ok(canonical) = path.canonicalize() {
            canonical
        } else {
            path
        }
    }

    /// Load a module file and parse/lower it.
    fn load_module_file(&mut self, path: &Path) -> Result<ModuleEntry, ModuleError> {
        // Check if file exists
        if !path.exists() {
            return Err(ModuleError::NotFound(path.to_path_buf()));
        }

        // Read the source
        let source = std::fs::read_to_string(path)?;

        // Parse
        let parse_result = crate::parser::Parser::parse(&source);
        if !parse_result.errors.is_empty() {
            return Err(ModuleError::ParseError(
                parse_result
                    .errors
                    .iter()
                    .map(|e| format!("{:?}", e))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let ast = parse_result.ast.ok_or_else(|| {
            ModuleError::ParseError("failed to parse module".to_string())
        })?;

        // Update base path for nested imports
        let old_base = self.base_path.clone();
        if let Some(parent) = path.parent() {
            self.base_path = parent.to_path_buf();
        }

        // Lower to HIR (without import resolution for now - that's handled separately)
        let mut lower_ctx = crate::hir::lower::LowerCtx::new();
        let hir = lower_ctx.lower_program(&ast).map_err(|errs| {
            ModuleError::ResolveError(
                errs.iter()
                    .map(|e| format!("{:?}", e))
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?;

        // Restore base path
        self.base_path = old_base;

        // Collect exports from the module
        let exports = self.collect_exports(&hir);

        Ok(ModuleEntry {
            hir,
            exports,
            path: path.to_path_buf(),
        })
    }

    /// Collect exported definitions from a HIR program.
    fn collect_exports(&self, hir: &HirProgram) -> HashMap<String, DefId> {
        let mut exports = HashMap::new();

        // For now, export all top-level definitions
        // A more complete implementation would only export explicitly exported items
        for (id, def) in &hir.defs {
            exports.insert(def.name.clone(), *id);
        }

        exports
    }

    /// Get a loaded module by path (if already loaded).
    pub fn get(&self, path: &Path) -> Option<&ModuleEntry> {
        self.cache.get(path)
    }

    /// Check if a module is already loaded.
    pub fn is_loaded(&self, import_path: &str) -> bool {
        let resolved_path = self.resolve_path(import_path);
        self.cache.contains_key(&resolved_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_module_loader_new() {
        let loader = ModuleLoader::new(PathBuf::from("/test"));
        assert_eq!(loader.base_path(), Path::new("/test"));
    }

    #[test]
    fn test_resolve_path_relative() {
        let loader = ModuleLoader::new(PathBuf::from("/project"));
        let resolved = loader.resolve_path("./synths/bass");
        assert!(resolved.to_string_lossy().contains("synths"));
        assert!(resolved.to_string_lossy().contains("bass"));
    }
}
