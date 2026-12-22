//! Read-only Markdown export, preserving source bytes outside attachment destinations.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use basa_core::frontmatter::split_frontmatter_bytes;
use basa_core::load::IndexResolver;
use basa_core::markdown::{
    Resolver,
    parse::rules::{WikiLinkNode, build_parser},
};
use basa_core::vault_paths::{dirname, safe_file_name};
use markdown_it::Node;
use markdown_it::plugins::cmark::{
    block::reference::Definition,
    inline::{image::Image, link::Link},
};

use crate::session::{Vault, VaultError};

fn io_error(path: &Path, source: io::Error) -> VaultError {
    VaultError::Io {
        path: path.to_path_buf(),
        source,
    }
}

impl Vault {
    fn export_source(
        &self,
        id: &str,
    ) -> Result<(&basa_core::model::PageMeta, Vec<u8>), VaultError> {
        let page = self
            .index()
            .state
            .pages
            .get(id)
            .filter(|p| p.trashed_at.is_none() && !basa_core::vault_paths::is_in_trash(&p.path))
            .filter(|_| !self.index().folder_only.contains(id))
            .ok_or_else(|| VaultError::NotFound(id.to_owned()))?;
        let path = crate::paths::resolve(self.root(), &page.path)
            .map_err(|e| io_error(self.root(), io::Error::other(e)))?;
        let bytes = fs::read(&path).map_err(|e| io_error(&path, e))?;
        Ok((page, bytes))
    }

    /// The stored body, with only the frontmatter block removed.
    pub fn page_markdown(&self, id: &str) -> Result<String, VaultError> {
        let (_, bytes) = self.export_source(id)?;
        let mut body = bytes;
        if let Some(span) = split_frontmatter_bytes(&body) {
            body.drain(span);
        }
        String::from_utf8(body)
            .map_err(|e| io_error(self.root(), io::Error::new(io::ErrorKind::InvalidData, e)))
    }

    /// Writes an export outside the vault without replacing an existing file or folder.
    pub fn export_markdown(&self, id: &str, destination: &Path) -> Result<PathBuf, VaultError> {
        let (page, bytes) = self.export_source(id)?;
        let destination = fs::canonicalize(destination).map_err(|e| io_error(destination, e))?;
        if destination.starts_with(self.root()) {
            return Err(io_error(
                &destination,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "export destination is inside the workspace",
                ),
            ));
        }
        let title = safe_file_name(&page.title, 80);
        let title = if title.is_empty() { "Untitled" } else { &title };
        let resolver = IndexResolver::new(self.index(), dirname(&page.path));
        let text = std::str::from_utf8(&bytes).ok();
        let mut edits = Vec::new();
        let mut files = Vec::new();
        if let Some(text) = text {
            let body_start = split_frontmatter_bytes(&bytes).map_or(0, |span| span.end);
            let body = &text[body_start..];
            let root = build_parser().parse(body);
            let mut references = HashSet::new();
            collect(
                &root,
                body,
                body_start,
                &resolver,
                &mut edits,
                &mut files,
                &mut references,
            );
            collect_definitions(
                &root,
                body,
                body_start,
                &resolver,
                &references,
                &mut edits,
                &mut files,
            );
        }
        if files.is_empty() {
            for n in 0.. {
                let suffix = if n == 0 {
                    String::new()
                } else {
                    format!(" {n}")
                };
                let path = destination.join(format!("{title}{suffix}.md"));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(mut file) => {
                        file.write_all(&bytes).map_err(|e| io_error(&path, e))?;
                        return Ok(path);
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(io_error(&path, e)),
                }
            }
            unreachable!()
        }
        let folder = (0..)
            .find_map(|n| {
                let suffix = if n == 0 {
                    String::new()
                } else {
                    format!(" {n}")
                };
                let path = destination.join(format!("{title}{suffix}"));
                match fs::create_dir(&path) {
                    Ok(()) => Some(Ok(path)),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                    Err(e) => Some(Err(io_error(&path, e))),
                }
            })
            .unwrap()?;
        let attachments = folder.join("attachments");
        fs::create_dir(&attachments).map_err(|e| io_error(&attachments, e))?;
        let mut names = HashMap::new();
        let mut used = HashSet::new();
        for source in files {
            if names.contains_key(&source) {
                continue;
            }
            let original = Path::new(&source)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("attachment");
            let stem = Path::new(original)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(original);
            let ext = Path::new(original).extension().and_then(|s| s.to_str());
            let mut n = 0;
            let name = loop {
                let suffix = if n == 0 {
                    String::new()
                } else {
                    format!(" {n}")
                };
                let candidate = format!(
                    "{stem}{suffix}{}",
                    ext.map(|e| format!(".{e}")).unwrap_or_default()
                );
                if used.insert(candidate.to_lowercase()) {
                    break candidate;
                }
                n += 1;
            };
            let src = crate::paths::resolve(self.root(), &source)
                .map_err(|e| io_error(self.root(), io::Error::other(e)))?;
            fs::copy(&src, attachments.join(&name)).map_err(|e| io_error(&src, e))?;
            names.insert(source, name);
        }
        let mut result = bytes;
        edits.sort_by_key(|e| e.0);
        for (start, end, source) in edits.into_iter().rev() {
            let name = &names[&source];
            // A Markdown destination cannot contain literal spaces unless enclosed in angle brackets.
            let replacement = format!("attachments/{}", name.replace(' ', "%20"));
            result.splice(start..end, replacement.bytes());
        }
        let path = folder.join(format!("{title}.md"));
        fs::write(&path, result).map_err(|e| io_error(&path, e))?;
        Ok(folder)
    }
}

fn collect(
    node: &Node,
    body: &str,
    offset: usize,
    resolver: &dyn Resolver,
    edits: &mut Vec<(usize, usize, String)>,
    files: &mut Vec<String>,
    references: &mut HashSet<String>,
) {
    if let (Some(wiki), Some(span)) = (node.cast::<WikiLinkNode>(), node.srcmap.as_ref())
        && resolver.resolve_page(&wiki.link.target).is_none()
        && let Some(file) = resolver.resolve_file(&wiki.link.target)
    {
        let (start, end) = span.get_byte_offsets();
        if let Some(source) = body.get(start..end)
            && let Some(open) = source.find("[[")
        {
            let a = open + 2;
            let b = source[a..]
                .find(['|', '#', '?', ']'])
                .map_or(source.len(), |n| a + n);
            if b > a {
                edits.push((offset + start + a, offset + start + b, file.file_id.clone()));
                files.push(file.file_id);
            }
        }
    }
    let url = node
        .cast::<Image>()
        .map(|n| n.url.as_str())
        .or_else(|| node.cast::<Link>().map(|n| n.url.as_str()));
    if let (Some(url), Some(span)) = (url, node.srcmap.as_ref())
        && let Some(file) = resolver.resolve_file(url)
    {
        let (start, end) = span.get_byte_offsets();
        if let Some(source) = body.get(start..end) {
            // Destination is the text following the closing label and opening parenthesis.
            if let Some(p) = source.rfind("](") {
                let mut a = p + 2;
                if source.as_bytes().get(a) == Some(&b'<') {
                    a += 1;
                }
                let b = source[a..]
                    .find(|c: char| {
                        c == '>' || c == ')' || c == '?' || c == '#' || c.is_whitespace()
                    })
                    .map_or(source.len(), |i| a + i);
                if b > a {
                    edits.push((offset + start + a, offset + start + b, file.file_id.clone()));
                    files.push(file.file_id);
                }
            } else {
                references.insert(file.file_id);
            }
        }
    }
    for child in &node.children {
        collect(child, body, offset, resolver, edits, files, references);
    }
}

fn collect_definitions(
    node: &Node,
    body: &str,
    offset: usize,
    resolver: &dyn Resolver,
    references: &HashSet<String>,
    edits: &mut Vec<(usize, usize, String)>,
    files: &mut Vec<String>,
) {
    if let (Some(def), Some(span)) = (node.cast::<Definition>(), node.srcmap.as_ref())
        && let Some(file) = resolver.resolve_file(&def.destination)
        && references.contains(&file.file_id)
    {
        let (start, end) = span.get_byte_offsets();
        if let Some(source) = body.get(start..end)
            && let Some(colon) = source.find("]:")
        {
            let mut a = colon + 2;
            while source
                .as_bytes()
                .get(a)
                .is_some_and(u8::is_ascii_whitespace)
            {
                a += 1;
            }
            if source.as_bytes().get(a) == Some(&b'<') {
                a += 1;
            }
            let b = source[a..]
                .find(|c: char| c == '>' || c == '?' || c == '#' || c.is_whitespace())
                .map_or(source.len(), |n| a + n);
            if b > a {
                edits.push((offset + start + a, offset + start + b, file.file_id.clone()));
                files.push(file.file_id);
            }
        }
    }
    for child in &node.children {
        collect_definitions(child, body, offset, resolver, references, edits, files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::session::OpenOptions as VaultOptions;

    #[test]
    fn exports_bytes_attachments_and_clashes() {
        let dir = TempDir::new("markdown-export");
        let root = dir.path().join("vault");
        let dest = dir.path().join("out");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::create_dir(&dest).unwrap();
        let plain = b"---\r\nid: plain\r\n---\r\n\r\nHello\r\n";
        fs::write(root.join("Plain.md"), plain).unwrap();
        let markdown = "---\nid: pictures\n---\n\n![a](images/a.png) ![again](images/a.png)\n![b](images/b.png) [file](images/doc.pdf)\n![[images/a.png]] [doc][ref]\n\n[ref]: images/doc.pdf\n";
        fs::write(root.join("Pictures.md"), markdown).unwrap();
        for (name, data) in [
            ("a.png", b"a".as_slice()),
            ("b.png", b"b"),
            ("doc.pdf", b"pdf"),
        ] {
            fs::write(root.join("images").join(name), data).unwrap();
        }
        let vault = Vault::open(
            &root,
            VaultOptions {
                state_root: Some(dir.path().join("state")),
            },
        )
        .unwrap();
        let path = vault.export_markdown("plain", &dest).unwrap();
        assert_eq!(fs::read(path).unwrap(), plain);
        assert_eq!(vault.page_markdown("plain").unwrap(), "\r\nHello\r\n");
        assert_eq!(
            vault
                .export_markdown("plain", &dest)
                .unwrap()
                .file_name()
                .unwrap(),
            "Plain 1.md"
        );
        let folder = vault.export_markdown("pictures", &dest).unwrap();
        assert_eq!(
            fs::read_to_string(folder.join("Pictures.md")).unwrap(),
            markdown.replace("images/", "attachments/")
        );
        for name in ["a.png", "b.png", "doc.pdf"] {
            assert_eq!(
                fs::read(folder.join("attachments").join(name)).unwrap(),
                fs::read(root.join("images").join(name)).unwrap()
            );
        }
        assert_eq!(fs::read_dir(folder.join("attachments")).unwrap().count(), 3);
        assert_eq!(
            vault
                .export_markdown("pictures", &dest)
                .unwrap()
                .file_name()
                .unwrap(),
            "Pictures 1"
        );
        assert!(vault.export_markdown("missing", &dest).is_err());
        assert!(vault.export_markdown("plain", &root).is_err());
    }
}
