use serde::{Deserialize, Serialize};

/// Two disjoint samples of comparable asking prices in one currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModifierContribution {
    pub with_median: f64,
    pub without_median: f64,
    pub with_count: usize,
    pub without_count: usize,
}

impl ModifierContribution {
    pub const MIN_LISTINGS: usize = 3;

    pub fn compare(with: &mut Vec<f64>, without: &mut Vec<f64>) -> Option<Self> {
        let with_median = median(with)?;
        let without_median = median(without)?;
        let result = Self {
            with_median,
            without_median,
            with_count: with.len(),
            without_count: without.len(),
        };
        result.percent().is_finite().then_some(result)
    }

    pub fn percent(&self) -> f64 {
        (1.0 - self.without_median / self.with_median) * 100.0
    }
}

fn median(values: &mut Vec<f64>) -> Option<f64> {
    values.retain(|value| value.is_finite() && *value > 0.0);
    if values.len() < ModifierContribution::MIN_LISTINGS {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    let low = values[(values.len() - 1) / 2];
    Some(low + (values[mid] - low) / 2.0)
}
