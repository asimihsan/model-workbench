//! Optional caller-defined ordering, independent of model and witness inputs.
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct Axis {
    pub label: String,
    pub values: Vec<String>,
}

impl Axis {
    pub fn blank(count: usize) -> Self {
        Self {
            label: String::new(),
            values: vec![String::new(); count],
        }
    }
    pub fn name(&self, index: usize) -> String {
        if self.label.trim().is_empty() {
            format!("Axis {}", index + 1)
        } else {
            self.label.trim().to_owned()
        }
    }
}

pub fn coordinates(axes: &[Axis], names: &[&str]) -> Result<Option<Vec<Vec<u8>>>, String> {
    if axes.is_empty() {
        return Ok(None);
    }
    if axes.len() > 64 || axes.iter().any(|axis| axis.values.len() != names.len()) {
        return Err("Reset the ordering for the current scenarios.".into());
    }
    let mut labels = BTreeSet::new();
    for (i, axis) in axes.iter().enumerate() {
        if !labels.insert(axis.name(i)) {
            return Err("Give each axis a distinct name.".into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut points = Vec::with_capacity(names.len());
    for (row, name) in names.iter().enumerate() {
        let mut point = Vec::with_capacity(axes.len());
        for (i, axis) in axes.iter().enumerate() {
            let text = &axis.values[row];
            let value = text
                .parse::<u8>()
                .ok()
                .filter(|_| text.len() <= 3 && text.bytes().all(|b| b.is_ascii_digit()))
                .ok_or_else(|| {
                    format!(
                        "Enter a whole number from 0 to 255 for {name} on {}.",
                        axis.name(i)
                    )
                })?;
            point.push(value);
        }
        if !seen.insert(point.clone()) {
            return Err(format!(
                "{name} repeats an earlier setting. Give each scenario a distinct combination."
            ));
        }
        points.push(point);
    }
    Ok(Some(points))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_preserves_identity_and_never_infers_a_default_order() {
        let names = ["A", "B"];
        assert_eq!(coordinates(&[], &names), Ok(None));
        for value in 0..=255u8 {
            let a = Axis {
                label: "Dispatch".into(),
                values: vec![value.to_string(), "0".into()],
            };
            let b = Axis {
                label: "Commit".into(),
                values: vec!["0".into(), "255".into()],
            };
            assert_eq!(
                coordinates(&[a, b], &names),
                Ok(Some(vec![vec![value, 0], vec![0, 255]]))
            );
        }
    }

    #[test]
    fn reject_incomplete_out_of_range_or_aliasing_settings() {
        for bad in ["", "-1", "+1", "1.5", "256", "1e1", "01"] {
            let a = Axis {
                label: String::new(),
                values: vec!["1".into(), bad.into()],
            };
            assert!(coordinates(&[a], &["A", "B"]).is_err());
        }
        assert!(coordinates(&[Axis::blank(1)], &["A", "B"]).is_err());
    }
}
