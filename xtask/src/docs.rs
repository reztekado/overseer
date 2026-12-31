// SPDX-License-Identifier: AGPL-3.0-only

//! The check of the documents in two languages.
//!
//! Each page in `doc/en` has a page with the same path in `doc/pt`. The first
//! line of the Portuguese page contains a checksum of the English page that
//! it agrees with. If the English page changes, the checksum is different, and
//! the Portuguese page is not current.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{Result, list, read};

const MARK_START: &str = "<!-- en: ";
const MARK_END: &str = " -->";

/// Finds missing pages and Portuguese pages that are not current.
///
/// A missing page is always an error. A page that is not current is an error
/// only if `strict` is true.
pub fn check(root: &Path, strict: bool) -> Result {
    let (missing, old) = compare(root)?;
    for page in &old {
        println!("Not current: doc/pt/{}", page.display());
    }
    if !missing.is_empty() {
        return Err(missing.join("\n"));
    }
    if strict && !old.is_empty() {
        return Err("Some Portuguese pages are not current.".to_owned());
    }
    if old.is_empty() {
        println!("All the Portuguese pages are current.");
    }
    Ok(())
}

/// Writes the checksum of each English page into its Portuguese page.
pub fn accept(root: &Path) -> Result {
    let (missing, old) = compare(root)?;
    if !missing.is_empty() {
        return Err(missing.join("\n"));
    }
    for page in old {
        let sum = checksum(&read(&root.join("doc/en").join(&page))?);
        let path = root.join("doc/pt").join(&page);
        let text = read(&path)?;
        let body = match mark(&text) {
            Some(_) => text.split_once('\n').map_or("", |(_, body)| body),
            None => &text,
        };
        std::fs::write(&path, format!("{MARK_START}{sum}{MARK_END}\n{body}"))
            .map_err(|error| format!("Cannot write {}: {error}", path.display()))?;
        println!("Accepted: doc/pt/{}", page.display());
    }
    Ok(())
}

/// Gives a message for each missing page, and the pages that are not current.
fn compare(root: &Path) -> Result<(Vec<String>, Vec<PathBuf>)> {
    let en = root.join("doc/en");
    let pt = root.join("doc/pt");
    let en_pages = pages(&en)?;
    let pt_pages = pages(&pt)?;

    let missing = (en_pages.difference(&pt_pages).map(|page| ("pt", page)))
        .chain(pt_pages.difference(&en_pages).map(|page| ("en", page)))
        .map(|(language, page)| format!("Missing: doc/{language}/{}", page.display()))
        .collect();

    let mut old = Vec::new();
    for page in en_pages.intersection(&pt_pages) {
        let sum = checksum(&read(&en.join(page))?);
        if mark(&read(&pt.join(page))?) != Some(sum.as_str()) {
            old.push(page.clone());
        }
    }
    Ok((missing, old))
}

/// The paths of all Markdown files in a folder, relative to that folder.
fn pages(folder: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for path in list(&next)? {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "md") {
                let page = path
                    .strip_prefix(folder)
                    .expect("the page is in the folder");
                found.insert(page.to_owned());
            }
        }
    }
    Ok(found)
}

/// The checksum in the first line of a Portuguese page.
fn mark(text: &str) -> Option<&str> {
    let line = text.lines().next()?;
    line.strip_prefix(MARK_START)?.strip_suffix(MARK_END)
}

/// FNV-1a, 64 bits. It finds changes, but it is not for security.
/// It ignores the type of line end, which can be different on Windows.
fn checksum(text: &str) -> String {
    let hash = text
        .bytes()
        .filter(|byte| *byte != b'\r')
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::{checksum, mark};

    #[test]
    fn checksum_agrees_with_the_published_values() {
        assert_eq!(checksum(""), "cbf29ce484222325");
        assert_eq!(checksum("a"), "af63dc4c8601ec8c");
        assert_eq!(checksum("foobar"), "85944171f73967e8");
    }

    #[test]
    fn checksum_ignores_the_line_end_type() {
        assert_eq!(checksum("a\r\nb\r\n"), checksum("a\nb\n"));
    }

    #[test]
    fn mark_is_only_in_the_first_line() {
        assert_eq!(mark("<!-- en: 0123 -->\n# Page\n"), Some("0123"));
        assert_eq!(mark("# Page\n<!-- en: 0123 -->\n"), None);
    }
}
