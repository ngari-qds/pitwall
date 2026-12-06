//! BRAIN's tabular record sets (`schema` + `records`), decoded into typed columns.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{BrainError, Result};

/// The value type BRAIN declares for a record-set property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropertyType {
    String,
    Integer,
    Decimal,
    Amount,
    Percent,
    Permyriad,
    Date,
    Time,
    Datetime,
    Year,
    #[serde(other)]
    Unknown,
}

impl PropertyType {
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            PropertyType::Integer
                | PropertyType::Decimal
                | PropertyType::Amount
                | PropertyType::Percent
                | PropertyType::Permyriad
                | PropertyType::Year
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ColumnData {
    Number(Vec<Option<f64>>),
    Text(Vec<Option<String>>),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Column {
    pub name: String,
    pub title: String,
    pub kind: PropertyType,
    pub data: ColumnData,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordSet {
    pub name: String,
    pub title: String,
    pub columns: Vec<Column>,
    pub rows: usize,
}

/// A record set as stored and shown: its columns and its rows as BRAIN served them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordTable {
    pub name: String,
    pub title: String,
    pub columns: Vec<TableColumn>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    pub name: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: PropertyType,
}

#[derive(Deserialize)]
struct RawProperty {
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(rename = "type", default = "unknown_type")]
    kind: PropertyType,
}

fn unknown_type() -> PropertyType {
    PropertyType::Unknown
}

#[derive(Deserialize)]
struct RawSchema {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    properties: Vec<RawProperty>,
}

#[derive(Deserialize)]
struct RawRecordSet {
    schema: RawSchema,
    #[serde(default)]
    records: Vec<Vec<Value>>,
}

impl RecordSet {
    /// Decodes BRAIN's record-set JSON. Numeric columns become `f64`; others become text.
    pub fn from_json(value: Value) -> Result<Self> {
        let raw: RawRecordSet =
            serde_json::from_value(value).map_err(|e| BrainError::Decode(format!("record set: {e}")))?;
        let rows = raw.records.len();
        let columns = raw
            .schema
            .properties
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let cells = raw
                    .records
                    .iter()
                    .map(|r| r.get(i).cloned().unwrap_or(Value::Null));
                let data = if p.kind.is_numeric() {
                    ColumnData::Number(cells.map(|v| v.as_f64()).collect())
                } else {
                    ColumnData::Text(
                        cells
                            .map(|v| match v {
                                Value::Null => None,
                                Value::String(s) => Some(s),
                                other => Some(other.to_string()),
                            })
                            .collect(),
                    )
                };
                Column {
                    title: p.title.unwrap_or_else(|| p.name.clone()),
                    name: p.name,
                    kind: p.kind,
                    data,
                }
            })
            .collect();
        Ok(Self {
            name: raw.schema.name.unwrap_or_default(),
            title: raw.schema.title.unwrap_or_default(),
            columns,
            rows,
        })
    }

    /// The set as a table of rows (numbers as numbers, missing cells as null).
    pub fn table(&self) -> RecordTable {
        let rows = (0..self.rows)
            .map(|i| {
                self.columns
                    .iter()
                    .map(|c| match &c.data {
                        ColumnData::Number(v) => v
                            .get(i)
                            .copied()
                            .flatten()
                            .and_then(serde_json::Number::from_f64)
                            .map_or(Value::Null, Value::Number),
                        ColumnData::Text(v) => v.get(i).cloned().flatten().map_or(Value::Null, Value::String),
                    })
                    .collect()
            })
            .collect();
        RecordTable {
            name: self.name.clone(),
            title: self.title.clone(),
            columns: self
                .columns
                .iter()
                .map(|c| TableColumn {
                    name: c.name.clone(),
                    title: c.title.clone(),
                    kind: c.kind,
                })
                .collect(),
            rows,
        }
    }

    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// A numeric column with missing cells as NaN.
    pub fn numbers(&self, name: &str) -> Option<Vec<f64>> {
        match &self.column(name)?.data {
            ColumnData::Number(v) => Some(v.iter().map(|x| x.unwrap_or(f64::NAN)).collect()),
            ColumnData::Text(_) => None,
        }
    }

    pub fn texts(&self, name: &str) -> Option<&[Option<String>]> {
        match &self.column(name)?.data {
            ColumnData::Text(v) => Some(v),
            ColumnData::Number(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_documented_shape() {
        let json = serde_json::json!({
            "schema": {"name": "pnl", "title": "PnL", "properties": [
                {"name": "date", "title": "Date", "type": "date"},
                {"name": "pnl", "title": "PnL", "type": "amount"},
                {"name": "mystery", "type": "hologram"}
            ]},
            "records": [["2020-01-02", 1250.5, 1], ["2020-01-03", null, 2]]
        });
        let rs = RecordSet::from_json(json).unwrap();
        assert_eq!(rs.rows, 2);
        assert_eq!(rs.numbers("pnl").unwrap()[0], 1250.5);
        assert!(rs.numbers("pnl").unwrap()[1].is_nan());
        assert_eq!(rs.texts("date").unwrap()[1].as_deref(), Some("2020-01-03"));
        assert_eq!(rs.column("mystery").unwrap().kind, PropertyType::Unknown);
    }

    #[test]
    fn a_set_becomes_a_table_of_rows() {
        let rs = RecordSet::from_json(serde_json::json!({
            "schema": {"name": "yearly-stats", "properties": [
                {"name": "year", "type": "year"}, {"name": "sharpe", "type": "decimal"}, {"name": "stage", "type": "string"}
            ]},
            "records": [[2021, 1.4, "IS"], [2022, null, "IS"]]
        }))
        .unwrap();
        let t = rs.table();
        assert_eq!(t.columns.len(), 3);
        assert_eq!(
            t.rows[0],
            vec![
                serde_json::json!(2021.0),
                serde_json::json!(1.4),
                serde_json::json!("IS")
            ]
        );
        assert_eq!(t.rows[1][1], Value::Null);
    }

    #[test]
    fn rejects_garbage() {
        assert!(RecordSet::from_json(serde_json::json!({"nope": 1})).is_err());
    }
}
