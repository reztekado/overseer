// SPDX-License-Identifier: AGPL-3.0-only

//! Playlists that contain the address of a station: M3U and PLS.

use super::hls::{self, Hls};

/// The largest number of addresses that overseer uses from one playlist.
const LARGEST: usize = 20;

/// The contents of a playlist.
#[derive(Clone, Debug, PartialEq)]
pub enum Playlist {
    /// The addresses, in their sequence. They can be relative.
    Addresses(Vec<String>),
    /// The playlist of an HLS stream, which has short files and not one stream.
    Hls(Option<Hls>),
}

/// Examines if an answer is a playlist. `first` is the start of its data, and
/// `path` is the path of its address.
pub fn is_playlist(first: &[u8], declared: Option<&str>, path: &str) -> bool {
    let first = start(first);
    if first.starts_with(b"#EXTM3U") || starts_with_name(first, b"[playlist]") {
        return true;
    }
    let declared = declared.is_some_and(|declared| {
        matches!(
            media_type(declared).as_str(),
            "audio/x-mpegurl"
                | "audio/mpegurl"
                | "application/x-mpegurl"
                | "application/mpegurl"
                | "application/vnd.apple.mpegurl"
                | "audio/x-scpls"
                | "audio/scpls"
                | "application/pls+xml"
        )
    });
    let path = path.split('?').next().unwrap_or_default();
    let ending = [".m3u", ".m3u8", ".pls"]
        .iter()
        .any(|ending| path.to_ascii_lowercase().ends_with(ending));
    // Some servers give this type or this name to the audio itself.
    (declared || ending)
        && !first.is_empty()
        && first
            .iter()
            .take(64)
            .all(|byte| *byte >= b' ' || byte.is_ascii_whitespace())
        && !first.starts_with(b"<")
}

/// The type without its parameters, in small letters.
pub fn media_type(declared: &str) -> String {
    let media = declared.split(';').next().unwrap_or_default();
    media.trim().to_ascii_lowercase()
}

/// Reads a playlist.
pub fn read(data: &[u8]) -> Playlist {
    let text = String::from_utf8_lossy(start(data));
    let pls = starts_with_name(text.as_bytes(), b"[playlist]");
    let mut addresses = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with(hls::MARK) {
            return Playlist::Hls(hls::read(&text));
        }
        let address = if pls {
            line.split_once('=')
                .filter(|(name, _)| starts_with_name(name.as_bytes(), b"file"))
                .map(|(_, address)| address.trim())
        } else {
            Some(line).filter(|line| !line.starts_with('#'))
        };
        if let Some(address) = address
            && !address.is_empty()
            && addresses.len() < LARGEST
        {
            addresses.push(address.to_owned());
        }
    }
    Playlist::Addresses(addresses)
}

/// The data without the mark of UTF-8 and without empty lines at its start.
fn start(data: &[u8]) -> &[u8] {
    data.strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(data)
        .trim_ascii_start()
}

fn starts_with_name(data: &[u8], name: &[u8]) -> bool {
    data.get(..name.len())
        .is_some_and(|data| data.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::{Playlist, is_playlist, read};

    fn addresses(data: &[u8]) -> Vec<String> {
        match read(data) {
            Playlist::Addresses(addresses) => addresses,
            Playlist::Hls(_) => panic!("this is not HLS"),
        }
    }

    #[test]
    fn reads_m3u() {
        let text = b"\xef\xbb\xbf#EXTM3U\r\n#EXTINF:-1,Radio\r\nhttp://a/live\r\n\r\n/b.mp3\r\n";
        assert_eq!(addresses(text), ["http://a/live", "/b.mp3"]);
        assert_eq!(addresses(b"http://a/"), ["http://a/"]);
        assert_eq!(addresses(&b"http://a/\n".repeat(1000)).len(), 20);
        assert_eq!(addresses(b"").len(), 0);
    }

    #[test]
    fn reads_pls() {
        let text = b"[Playlist]\nNumberOfEntries=2\nFile1=http://a/?x=1\nTitle1=File\n\
                     Length1=-1\nfile2 = http://b/\nVersion=2\n";
        assert_eq!(addresses(text), ["http://a/?x=1", "http://b/"]);
    }

    #[test]
    fn recognizes_hls() {
        let text = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nlow.m3u8\n";
        assert!(matches!(read(text), Playlist::Hls(Some(_))));
        let text = b"#EXTM3U\n#EXT-X-VERSION:3\n";
        assert_eq!(read(text), Playlist::Hls(None));
    }

    #[test]
    fn finds_playlists() {
        let m3u = Some("audio/x-mpegurl; charset=utf-8");
        assert!(is_playlist(b"#EXTM3U\n", Some("text/plain"), "/"));
        assert!(is_playlist(b"[playlist]\n", None, "/"));
        assert!(is_playlist(b"http://a/", m3u, "/"));
        assert!(is_playlist(b"http://a/", None, "/live.M3U?x=1"));
        // Audio with an incorrect type, and an error page.
        assert!(!is_playlist(b"\xff\xfb\x90\x64\0\0", m3u, "/live.m3u"));
        assert!(!is_playlist(b"<html>", None, "/live.m3u"));
        assert!(!is_playlist(b"http://a/", Some("audio/mpeg"), "/live"));
    }
}
