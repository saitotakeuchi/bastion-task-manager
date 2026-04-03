use serde::Deserialize;

use crate::response::PaginationMeta;

const DEFAULT_LIMIT: i64 = 25;
const MAX_LIMIT: i64 = 100;
const DEFAULT_OFFSET: i64 = 0;

/// Query parameters for pagination. Extracted from `?limit=10&offset=5`.
#[derive(Debug, Deserialize)]
pub struct Pagination {
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

impl Pagination {
    /// Returns the effective limit, clamped to [1, MAX_LIMIT].
    pub fn effective_limit(&self) -> i64 {
        self.limit
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT)
    }

    /// Returns the effective offset, floored to 0.
    pub fn effective_offset(&self) -> i64 {
        self.offset
            .unwrap_or(DEFAULT_OFFSET)
            .max(0)
    }

    /// Build pagination metadata from the total count.
    pub fn meta(&self, total: i64) -> PaginationMeta {
        let limit = self.effective_limit();
        let offset = self.effective_offset();
        PaginationMeta {
            total,
            limit,
            offset,
            has_more: offset + limit < total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let p = Pagination {
            limit: None,
            offset: None,
        };
        assert_eq!(p.effective_limit(), 25);
        assert_eq!(p.effective_offset(), 0);
    }

    #[test]
    fn explicit_values() {
        let p = Pagination {
            limit: Some(10),
            offset: Some(5),
        };
        assert_eq!(p.effective_limit(), 10);
        assert_eq!(p.effective_offset(), 5);
    }

    #[test]
    fn limit_clamped_to_max() {
        let p = Pagination {
            limit: Some(500),
            offset: None,
        };
        assert_eq!(p.effective_limit(), 100);
    }

    #[test]
    fn negative_offset_defaults_to_zero() {
        let p = Pagination {
            limit: None,
            offset: Some(-10),
        };
        assert_eq!(p.effective_offset(), 0);
    }

    #[test]
    fn has_more_computed_correctly() {
        let p = Pagination {
            limit: Some(10),
            offset: Some(0),
        };
        let meta = p.meta(25);
        assert!(meta.has_more); // 0 + 10 < 25

        let p2 = Pagination {
            limit: Some(10),
            offset: Some(20),
        };
        let meta2 = p2.meta(25);
        assert!(!meta2.has_more); // 20 + 10 >= 25
    }

    #[test]
    fn from_query_string() {
        let p: Pagination = serde_json::from_str(r#"{"limit": 10, "offset": 5}"#).unwrap();
        assert_eq!(p.effective_limit(), 10);
        assert_eq!(p.effective_offset(), 5);
    }

    #[test]
    fn from_empty_query_string() {
        let p: Pagination = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(p.effective_limit(), 25);
        assert_eq!(p.effective_offset(), 0);
    }
}
