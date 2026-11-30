use crate::{Category, ElementId, Ray, Solid};
use glam::DVec3;

/// The model's derived geometry: the solids the 3D renderer draws and picks.
#[derive(Debug, Clone, Default)]
pub struct ModelGeometry {
    pub solids: Vec<Solid>,
}

impl ModelGeometry {
    /// The box around every solid; `None` with none.
    pub fn bounds(&self) -> Option<(DVec3, DVec3)> {
        self.solids
            .iter()
            .filter_map(Solid::bounds)
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// The nearest solid along `ray` among the elements `shown` accepts.
    pub fn pick_where(
        &self,
        ray: Ray,
        shown: &mut dyn FnMut(ElementId) -> bool,
    ) -> Option<(ElementId, f64)> {
        self.nearest(ray, &mut |s| shown(s.element))
    }

    /// Closest element hit by `ray`, skipping categories in `hidden`.
    pub fn pick(&self, ray: Ray, hidden: &[Category]) -> Option<(ElementId, f64)> {
        self.nearest(ray, &mut |s| !hidden.contains(&s.category))
    }

    /// The nearest hit among the solids `accept` takes (on a tie, the first
    /// solid). Solids are tried in the order the ray meets their boxes, until
    /// the next box lies beyond the nearest hit.
    fn nearest(
        &self,
        ray: Ray,
        accept: &mut dyn FnMut(&Solid) -> bool,
    ) -> Option<(ElementId, f64)> {
        let mut boxes: Vec<(f64, usize)> = (self.solids.iter().enumerate())
            .filter_map(|(i, s)| {
                let (lo, hi) = s.bounds()?;
                Some((crate::solid::ray_box(ray, lo, hi)?, i))
            })
            .collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(f64, usize)> = None;
        for (entry, i) in boxes {
            let limit = best.map_or(f64::INFINITY, |(t, _)| t);
            if entry > limit {
                break;
            }
            let Some(solid) = self.solids.get(i) else {
                continue;
            };
            let Some(t) = solid.raycast_within(ray, limit) else {
                continue;
            };
            let closer = best.is_none_or(|(bt, bi)| t < bt || (t == bt && i < bi));
            if closer && accept(solid) {
                best = Some((t, i));
            }
        }
        best.and_then(|(t, i)| Some((self.solids.get(i)?.element, t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn cube(n: u128, x: f64, category: Category) -> Solid {
        let mut s = Solid::new(ElementId(uuid::Uuid::from_u128(n)), category, [0; 3]);
        s.add_box(
            DVec2::new(x, 0.0),
            DVec2::X,
            DVec2::Y,
            -0.5,
            0.5,
            -0.5,
            0.5,
            0.0,
            1.0,
        );
        s
    }

    #[test]
    fn picks_take_the_nearest_shown_solid() {
        let geom = ModelGeometry {
            solids: vec![cube(2, 5.0, Category::Beam), cube(1, 2.0, Category::Column)],
        };
        let ray = Ray {
            origin: DVec3::new(-10.0, 0.0, 0.5),
            dir: DVec3::X,
        };
        let id = |n: u128| ElementId(uuid::Uuid::from_u128(n));
        let (hit, t) = geom.pick(ray, &[]).unwrap();
        assert_eq!(hit, id(1));
        assert!((t - 11.5).abs() < 1e-9, "{t}");
        assert_eq!(
            geom.pick(ray, &[Category::Column]).map(|h| h.0),
            Some(id(2))
        );
        assert_eq!(
            geom.pick_where(ray, &mut |e| e != id(1)).map(|h| h.0),
            Some(id(2))
        );
        let away = Ray {
            dir: -DVec3::X,
            ..ray
        };
        assert!(geom.pick(away, &[]).is_none());
        let (lo, hi) = geom.bounds().unwrap();
        assert_eq!(
            (lo, hi),
            (DVec3::new(1.5, -0.5, 0.0), DVec3::new(5.5, 0.5, 1.0))
        );
    }
}
