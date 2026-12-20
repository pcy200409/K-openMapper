//! Hanging an object already on the map onto another's attachment point (`[attachObj]`), as
//! OMSI 2's editor does with "Attach to Object...": a signal head onto its pole's arm, a sign
//! onto its post. It goes to the point nearest where it stood, and can be moved to another point
//! or taken off again, standing free where it hung.

use super::*;
use crate::place::Pose;

/// Where the points of `parent` (a free object, or a row laid along a road) are, in the world.
/// None: it is no such record, or its model is not loaded.
pub(crate) fn hang_points(doc: &Document, assets: &mut Assets, pk: TileKey, parent: i64) -> Option<Vec<DVec3>> {
    let t = doc.tiles.get(&pk)?;
    let (pose, model) = if let Some(p) = t.tile.objects.iter().find(|o| o.id == parent) {
        let m = assets.object(&p.file)?;
        (Pose::of_object(doc.object_world(pk, p, m.abs_height), p.rot), m)
    } else {
        let a = t.tile.spline_attachments.iter().find(|a| a.id == parent && a.repeater.is_none())?;
        let m = assets.object(&a.file)?;
        (crate::selection::attachment_first(doc, pk, parent)?.pose, m)
    };
    Some(model.attachments.iter().map(|at| pose.attached(at, [0.0; 3]).pos).collect())
}

/// The heading (map degrees) a pose faces.
fn heading_of_pose(p: &Pose) -> f64 {
    let f = p.rot.transform_vector3(glam::Vec3::Y).as_dvec3();
    roads::norm_deg(roads::heading_of(f.truncate()))
}

impl Editor {
    /// Hang every one of these objects on object `parent` of tile `pk`, each on the point
    /// nearest where it stands now, as one step: from then on it is an `[attachObj]` record of
    /// that tile, keeping its IDCode, labels, link (`[varparent]`) and rules. One already hanging
    /// on something moves over. `Err` says why none could.
    pub fn hang_on(&mut self, assets: &mut Assets, many: &[(TileKey, i64)], pk: TileKey, parent: i64) -> Result<usize, &'static str> {
        let Some(doc) = self.doc.as_ref() else { return Err("") };
        if doc.tiles.get(&pk).map(|t| t.tile.attach_objects.iter().any(|o| o.id == parent)).unwrap_or(false) {
            return Err(tr("That object hangs on another itself: hang it on a free object or on a row along a road", "Тот объект сам висит на другом: вешайте на свободный объект или на ряд вдоль дороги"));
        }
        let Some(points) = hang_points(doc, assets, pk, parent) else {
            return Err(tr("That is no object to hang on", "На это нельзя повесить объект"));
        };
        if points.is_empty() {
            return Err(tr("That object has no points to hang objects on", "У того объекта нет точек для крепления"));
        }
        let mut why = "";
        let mut planned: Vec<(TileKey, MapObject)> = Vec::new();
        for &(k, id) in many {
            if id == parent && k == pk {
                continue;
            }
            let Some(o) = crate::selection::any_object(doc, k, id).cloned() else { continue };
            // (one carrying others of its own would leave them behind: OMSI 2 hangs nothing on a hanging object)
            if doc.tiles.get(&k).map(|t| t.tile.attach_objects.iter().any(|a| a.parent_id == Some(id))).unwrap_or(false) {
                if why.is_empty() {
                    why = tr("An object something hangs on cannot be hung on another", "Объект, на котором что-то висит, нельзя повесить на другой");
                }
                continue;
            }
            let Some((pose, _)) = crate::ed_snap::pose_of_map_object(doc, assets, k, id) else { continue };
            let at = points.iter().enumerate().min_by(|a, b| (*a.1 - pose.pos).length_squared().total_cmp(&(*b.1 - pose.pos).length_squared())).map(|(i, _)| i).unwrap_or(0);
            // (a free object takes the point's own way; one moving over keeps its turn on the point)
            let rot = if o.parent_id.is_some() { o.rot } else { [0.0; 3] };
            planned.push((k, MapObject { pos: [0.0; 3], rot, parent_id: Some(parent), attach_index: at, ..o }));
        }
        if planned.is_empty() {
            return Err(if why.is_empty() { tr("No object to hang", "Нечего вешать") } else { why });
        }
        let Some(doc) = self.doc.as_mut() else { return Err("") };
        self.history.begin(tr("Hang on an object", "Повесить на объект"));
        self.history.touch_tile(doc, pk);
        let mut moved = Vec::new();
        for (k, rec) in planned {
            self.history.touch_tile(doc, k);
            let id = rec.id;
            if let Some(t) = doc.tiles.get_mut(&k) {
                t.tile.objects.retain(|o| o.id != id);
                t.tile.attach_objects.retain(|o| o.id != id);
                t.touch_content();
            }
            if let Some(t) = doc.tiles.get_mut(&pk) {
                t.tile.attach_objects.push(rec);
                t.touch_content();
            }
            moved.push(Sel::Object(pk, id));
        }
        self.history.commit();
        let n = moved.len();
        self.set_selection(moved);
        Ok(n)
    }

    /// Which point of its parent a hanging object hangs on.
    pub fn set_hang_point(&mut self, k: TileKey, id: i64, at: usize) {
        let Some(doc) = self.doc.as_mut() else { return };
        if !doc.tiles.get(&k).map(|t| t.tile.attach_objects.iter().any(|o| o.id == id && o.parent_id.is_some() && o.attach_index != at)).unwrap_or(false) {
            return;
        }
        self.history.begin(tr("Hang on another point", "Повесить на другую точку"));
        self.history.touch_tile(doc, k);
        let t = doc.tiles.get_mut(&k).unwrap();
        if let Some(o) = t.tile.attach_objects.iter_mut().find(|o| o.id == id) {
            o.attach_index = at;
        }
        t.touch_content();
        self.history.commit();
    }

    /// Take every hanging one of these off what it hangs on, as one step: each stands free
    /// where it hung, turned the way it faced (its pitch and bank on the arm are not kept),
    /// keeping its IDCode, labels, link and rules. How many came off.
    pub fn unhang(&mut self, assets: &mut Assets, many: &[(TileKey, i64)]) -> usize {
        let Some(doc) = self.doc.as_ref() else { return 0 };
        let mut planned: Vec<(TileKey, MapObject)> = Vec::new();
        for &(k, id) in many {
            let Some(o) = doc.tiles.get(&k).and_then(|t| t.tile.attach_objects.iter().find(|o| o.id == id && o.parent_id.is_some())).cloned() else { continue };
            let Some((pose, model)) = crate::ed_snap::pose_of_map_object(doc, assets, k, id) else { continue };
            let org = tile_origin(k);
            let p = pose.pos;
            let z = if model.abs_height { p.z } else { p.z - doc.ground(p.truncate()) };
            planned.push((k, MapObject { pos: [p.x - org.x, p.y - org.y, z], rot: [heading_of_pose(&pose), 0.0, 0.0], parent_id: None, attach_index: 0, ..o }));
        }
        if planned.is_empty() {
            return 0;
        }
        let Some(doc) = self.doc.as_mut() else { return 0 };
        self.history.begin(tr("Take off what it hangs on", "Снять с крепления"));
        let mut freed = Vec::new();
        for (k, rec) in planned {
            self.history.touch_tile(doc, k);
            let id = rec.id;
            let t = doc.tiles.get_mut(&k).unwrap();
            t.tile.attach_objects.retain(|o| o.id != id);
            t.tile.objects.push(rec);
            t.touch_content();
            freed.push(Sel::Object(k, id));
        }
        self.history.commit();
        let n = freed.len();
        self.set_selection(freed);
        n
    }

    /// The objects of the selection (free or hanging; not rows along a road).
    pub fn selected_objects(&self) -> Vec<(TileKey, i64)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        self.selection().into_iter().filter_map(|s| match s {
            Sel::Object(k, id) => crate::selection::any_object(doc, k, id).map(|_| (k, id)),
            _ => None,
        }).collect()
    }

    /// Object `id` takes its state from the object with IDCode `parent`, typed in as OMSI 2's
    /// "Parent to..." box takes it. `Err` when no record has that IDCode, or the link would close
    /// a ring.
    pub fn link_by_id(&mut self, many: &[(TileKey, i64)], parent: i64) -> Result<(), &'static str> {
        let Some(doc) = self.doc.as_ref() else { return Err("") };
        if crate::selection::file_by_id(doc, parent).is_none() {
            return Err(tr("No object on the map has that IDCode", "На карте нет объекта с таким IDCode"));
        }
        match many {
            [] => Err(""),
            [(k, id)] if *id == parent => {
                let _ = k;
                Err(tr("An object cannot take its state from itself", "Объект не может брать состояние от самого себя"))
            }
            [(k, id)] => {
                if self.link_rings(*id, parent) {
                    return Err(tr("That object already takes its state from this one", "Тот объект сам берёт состояние от этого"));
                }
                self.set_var_parent(*k, *id, Some(parent));
                Ok(())
            }
            _ => {
                self.link_many_to(many, parent);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::flat_map;

    /// A map of one tile with a pole carrying two points (at 3 m up: one 2 m to the right on
    /// its arm, one on the pole) and a signal head standing free beside it.
    struct Pole {
        dir: std::path::PathBuf,
        assets: Assets,
        ed: Editor,
    }

    impl Drop for Pole {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn pole(name: &str) -> Pole {
        let dir = std::env::temp_dir().join(format!("openmapper-hang-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let obj = dir.join("Sceneryobjects").join("Sig");
        std::fs::create_dir_all(&obj).unwrap();
        std::fs::write(obj.join("pole.sco"), "[new_attachment]\r\nattach_trans\r\n2\r\n0\r\n3\r\n\r\n[new_attachment]\r\nattach_trans\r\n0\r\n0\r\n3\r\n").unwrap();
        std::fs::write(obj.join("head.sco"), "[onlyeditor]\r\n").unwrap();
        std::fs::write(obj.join("cube.sco"), "[onlyeditor]\r\n\r\n[traffic_lights_group]\r\n100\r\n").unwrap();
        let mut assets = Assets::new(dir.clone(), dir.clone());
        for f in ["pole", "head", "cube"] {
            assert!(assets.object_wait(&format!("Sceneryobjects\\Sig\\{f}.sco"), 5000).is_some(), "{f} is read");
        }
        assert_eq!(assets.object("Sceneryobjects\\Sig\\pole.sco").unwrap().attachments.len(), 2);
        let mut doc = flat_map(1);
        let t = doc.tiles.get_mut(&(0, 0)).unwrap();
        t.tile.objects.push(MapObject { file: "Sceneryobjects\\Sig\\pole.sco".into(), id: 1, pos: [100.0, 100.0, 0.0], ..Default::default() });
        t.tile.objects.push(MapObject { file: "Sceneryobjects\\Sig\\head.sco".into(), id: 2, pos: [101.5, 100.2, 3.0], rot: [40.0, 0.0, 0.0], extra: vec!["3".into()], ..Default::default() });
        t.tile.objects.push(MapObject { file: "Sceneryobjects\\Sig\\cube.sco".into(), id: 3, pos: [110.0, 120.0, 0.0], ..Default::default() });
        let mut ed = Editor::default();
        ed.open(doc);
        Pole { dir, assets, ed }
    }

    fn hanging(ed: &Editor, id: i64) -> Option<MapObject> {
        ed.doc.as_ref()?.tiles[&(0, 0)].tile.attach_objects.iter().find(|o| o.id == id).cloned()
    }

    #[test]
    fn a_free_signal_head_hangs_on_the_nearest_point_of_the_pole() {
        let mut p = pole("near");
        assert_eq!(p.ed.hang_on(&mut p.assets, &[((0, 0), 2)], (0, 0), 1), Ok(1));
        let h = hanging(&p.ed, 2).expect("an [attachObj] record now");
        assert_eq!((h.parent_id, h.attach_index), (Some(1), 0), "the arm's point is nearer than the pole's");
        assert_eq!(h.extra, vec!["3".to_string()], "its labels go with it");
        assert!(p.ed.doc.as_ref().unwrap().object((0, 0), 2).is_none(), "no longer free");
        let (pose, _) = crate::ed_snap::pose_of_map_object(p.ed.doc.as_ref().unwrap(), &mut p.assets, (0, 0), 2).unwrap();
        assert!((pose.pos - DVec3::new(102.0, 100.0, 3.0)).length() < 1e-3, "at the arm's point: {:?}", pose.pos);
        // another point, then off again: free, where it hung
        p.ed.set_hang_point((0, 0), 2, 1);
        assert_eq!(hanging(&p.ed, 2).unwrap().attach_index, 1);
        assert_eq!(p.ed.unhang(&mut p.assets, &[((0, 0), 2)]), 1);
        let o = p.ed.doc.as_ref().unwrap().object((0, 0), 2).cloned().expect("free again");
        assert!((o.pos[0] - 100.0).abs() < 1e-3 && (o.pos[1] - 100.0).abs() < 1e-3 && (o.pos[2] - 3.0).abs() < 1e-3, "where it hung: {:?}", o.pos);
        assert!(o.parent_id.is_none() && hanging(&p.ed, 2).is_none());
        // the whole of it undone step by step
        p.ed.undo();
        p.ed.undo();
        p.ed.undo();
        let o = p.ed.doc.as_ref().unwrap().object((0, 0), 2).cloned().expect("free as at first");
        assert_eq!((o.pos, o.rot), ([101.5, 100.2, 3.0], [40.0, 0.0, 0.0]));
        assert!(hanging(&p.ed, 2).is_none());
    }

    #[test]
    fn nothing_hangs_on_an_object_without_points_or_on_itself() {
        let mut p = pole("none");
        assert!(p.ed.hang_on(&mut p.assets, &[((0, 0), 2)], (0, 0), 3).is_err(), "the cube has no points");
        assert!(p.ed.hang_on(&mut p.assets, &[((0, 0), 1)], (0, 0), 1).is_err(), "not on itself");
        assert!(p.ed.doc.as_ref().unwrap().object((0, 0), 2).is_some());
        // a hanging one carries nothing
        p.ed.hang_on(&mut p.assets, &[((0, 0), 2)], (0, 0), 1).unwrap();
        assert!(p.ed.hang_on(&mut p.assets, &[((0, 0), 3)], (0, 0), 2).is_err());
    }

    #[test]
    fn a_head_is_linked_to_its_cube_by_the_idcode_typed_in() {
        let mut p = pole("link");
        assert!(p.ed.link_by_id(&[((0, 0), 2)], 99).is_err(), "no such IDCode");
        assert!(p.ed.link_by_id(&[((0, 0), 2)], 2).is_err(), "not itself");
        assert_eq!(p.ed.link_by_id(&[((0, 0), 2)], 3), Ok(()));
        assert_eq!(crate::selection::var_parent_of(p.ed.doc.as_ref().unwrap(), 2), Some(3));
        // hanging it on the pole keeps the link
        p.ed.hang_on(&mut p.assets, &[((0, 0), 2)], (0, 0), 1).unwrap();
        assert_eq!(hanging(&p.ed, 2).unwrap().var_parent, Some(3));
        // the cube cannot then take its state from the head
        assert!(p.ed.link_by_id(&[((0, 0), 3)], 2).is_err(), "a ring");
    }
}
