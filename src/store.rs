//! The index on disk: one SQLite file in the app's own folder. Videos are never written to.

use anyhow::Result;
use half::f16;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{collections::HashMap, path::Path, time::Duration};

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub videos: u32,
    pub failed: u32,
    /// False while its drive is unplugged.
    pub online: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Video {
    pub id: i64,
    pub folder: i64,
    pub path: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub secs: Vec<u32>,
    pub sharp: Vec<f32>,
    /// All frame vectors, back to back.
    pub vecs: Vec<f32>,
}

pub struct Known {
    pub id: i64,
    pub size: i64,
    pub modified: i64,
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
             CREATE TABLE IF NOT EXISTS videos (
               id INTEGER PRIMARY KEY,
               folder INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
               path TEXT NOT NULL UNIQUE, size INTEGER NOT NULL, modified INTEGER NOT NULL,
               duration REAL NOT NULL, width INTEGER NOT NULL, height INTEGER NOT NULL, error TEXT);
             CREATE INDEX IF NOT EXISTS videos_folder ON videos(folder);
             CREATE TABLE IF NOT EXISTS frames (
               video INTEGER NOT NULL REFERENCES videos(id) ON DELETE CASCADE,
               sec INTEGER NOT NULL, sharp REAL NOT NULL, vec BLOB NOT NULL,
               PRIMARY KEY (video, sec)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS pictures (
               video INTEGER NOT NULL REFERENCES videos(id) ON DELETE CASCADE,
               sec INTEGER NOT NULL, jpg BLOB NOT NULL, PRIMARY KEY (video, sec));",
        )?;
        Ok(Self { db })
    }

    /// Folders never overlap: one inside another is refused, and a parent takes over the videos of its children.
    pub fn add_folder(&mut self, path: &str) -> Result<bool> {
        let new = Path::new(path);
        let old = self.folders()?;
        if old.iter().any(|f| new.starts_with(&f.path)) {
            return Ok(false);
        }
        let tx = self.db.transaction()?;
        tx.execute("INSERT INTO folders(path) VALUES (?)", [path])?;
        let id = tx.last_insert_rowid();
        for f in old.iter().filter(|f| Path::new(&f.path).starts_with(new)) {
            tx.execute("UPDATE videos SET folder = ? WHERE folder = ?", [id, f.id])?;
            tx.execute("DELETE FROM folders WHERE id = ?", [f.id])?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn remove_folder(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM folders WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut q = self.db.prepare(
            "SELECT f.id, f.path, COUNT(v.id) - COUNT(v.error), COUNT(v.error)
             FROM folders f LEFT JOIN videos v ON v.folder = f.id GROUP BY f.id ORDER BY f.id",
        )?;
        let rows = q.query_map([], |r| {
            let path: String = r.get(1)?;
            Ok(Folder { id: r.get(0)?, online: Path::new(&path).is_dir(), path, videos: r.get(2)?, failed: r.get(3)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Videos that couldn't be read, and why.
    pub fn failures(&self) -> Result<Vec<(String, String)>> {
        let mut q = self.db.prepare("SELECT path, error FROM videos WHERE error IS NOT NULL ORDER BY path")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn known(&self, folder: i64) -> Result<HashMap<String, Known>> {
        let mut q = self.db.prepare("SELECT path, id, size, modified FROM videos WHERE folder = ?")?;
        let rows = q.query_map([folder], |r| {
            Ok((r.get(0)?, Known { id: r.get(1)?, size: r.get(2)?, modified: r.get(3)? }))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_video(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM videos WHERE id = ?", [id])?;
        Ok(())
    }

    /// Saves a whole video at once, so a crash never leaves half of one behind.
    pub fn save(&mut self, v: &mut Video, size: i64, modified: i64, jpgs: &[Vec<u8>], error: Option<&str>) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM videos WHERE path = ?", [&v.path])?;
        tx.execute(
            "INSERT INTO videos(folder, path, size, modified, duration, width, height, error) VALUES (?,?,?,?,?,?,?,?)",
            params![v.folder, v.path, size, modified, v.duration, v.width, v.height, error],
        )?;
        v.id = tx.last_insert_rowid();
        {
            let mut f = tx.prepare("INSERT INTO frames(video, sec, sharp, vec) VALUES (?,?,?,?)")?;
            let mut p = tx.prepare("INSERT INTO pictures(video, sec, jpg) VALUES (?,?,?)")?;
            for (i, sec) in v.secs.iter().enumerate() {
                let vec = &v.vecs[i * crate::model::DIM..(i + 1) * crate::model::DIM];
                let bytes: Vec<u8> = vec.iter().flat_map(|x| f16::from_f32(*x).to_le_bytes()).collect();
                f.execute(params![v.id, sec, v.sharp[i], bytes])?;
                p.execute(params![v.id, sec, jpgs[i]])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load(&self) -> Result<Vec<Video>> {
        let mut q = self.db.prepare(
            "SELECT id, folder, path, duration, width, height FROM videos WHERE error IS NULL ORDER BY id",
        )?;
        let mut videos = q
            .query_map([], |r| {
                Ok(Video {
                    id: r.get(0)?, folder: r.get(1)?, path: r.get(2)?,
                    duration: r.get(3)?, width: r.get(4)?, height: r.get(5)?, ..Default::default()
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let at: HashMap<i64, usize> = videos.iter().enumerate().map(|(i, v)| (v.id, i)).collect();
        let mut q = self.db.prepare("SELECT video, sec, sharp, vec FROM frames ORDER BY video, sec")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let Some(&i) = at.get(&r.get(0)?) else { continue };
            let v = &mut videos[i];
            v.secs.push(r.get(1)?);
            v.sharp.push(r.get(2)?);
            let b = r.get_ref(3)?.as_blob()?;
            v.vecs.extend(b.chunks_exact(2).map(|b| f16::from_le_bytes([b[0], b[1]]).to_f32()));
        }
        Ok(videos)
    }

    pub fn picture(&self, video: i64, sec: u32) -> Result<Option<Vec<u8>>> {
        Ok(self
            .db
            .query_row("SELECT jpg FROM pictures WHERE video = ? AND sec = ?", params![video, sec], |r| r.get(0))
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_merges_folders() {
        let mut s = Store::open(Path::new(":memory:")).unwrap();
        assert!(s.add_folder("/v/trip").unwrap());
        assert!(!s.add_folder("/v/trip/day1").unwrap());
        let mut v = Video {
            folder: s.folders().unwrap()[0].id, path: "/v/trip/a.mov".into(), duration: 2.0, width: 4, height: 3,
            secs: vec![0, 1], sharp: vec![200.0, 5.0], vecs: vec![0.25; 2 * crate::model::DIM], ..Default::default()
        };
        s.save(&mut v, 10, 20, &[vec![1], vec![2]], None).unwrap();
        s.save(&mut v, 11, 21, &[vec![1], vec![3]], None).unwrap();
        assert!(s.add_folder("/v").unwrap());
        let f = s.folders().unwrap();
        assert_eq!((f.len(), f[0].videos), (1, 1));
        let back = s.load().unwrap();
        assert_eq!((back.len(), &back[0].vecs, &back[0].secs), (1, &v.vecs, &v.secs));
        assert_eq!(s.picture(v.id, 1).unwrap(), Some(vec![3]));
        s.remove_folder(f[0].id).unwrap();
        assert!(s.load().unwrap().is_empty());
        assert_eq!(s.picture(v.id, 1).unwrap(), None);
    }
}
