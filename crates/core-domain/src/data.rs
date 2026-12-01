use crate::NoteId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetFile {
    pub path: String,
    pub headers: Vec<String>,
    pub revision: String,
    pub row_count: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetOrder {
    pub filter: String,
    pub filter_column: Option<u32>,
    pub sort_column: Option<u32>,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetQuery {
    pub path: String,
    pub revision: String,
    pub order: SheetOrder,
    pub offset: u32,
    pub limit: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetRow {
    pub row: u32,
    pub values: Vec<String>,
    pub computed: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetPage {
    pub total: u32,
    pub rows: Vec<SheetRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SheetEdit {
    pub row: u32,
    pub column: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteViewQuery {
    pub folder: String,
    pub filter: String,
    pub filter_field: Option<String>,
    pub sort_field: Option<String>,
    pub descending: bool,
    pub date_field: Option<String>,
    pub month: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteViewRow {
    pub id: NoteId,
    pub title: String,
    pub path: String,
    #[ts(type = "Record<string, string>")]
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteViewPage {
    pub fields: Vec<String>,
    pub total: u32,
    pub rows: Vec<NoteViewRow>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_filter_and_sort_use_camel_case() {
        let order: SheetOrder = serde_json::from_str(
            r#"{"filter":"energy","filterColumn":0,"sortColumn":1,"descending":true}"#,
        )
        .expect("order");
        assert_eq!(order.sort_column, Some(1));
        assert_eq!(
            serde_json::to_value(order).expect("json")["filterColumn"],
            0
        );
    }
}
