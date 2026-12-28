use super::{MutationError, database_error};
use openmis_domain::entities::values::{Multiplicity, PropertyValue, ScalarValue};
use sqlx::{PgConnection, Postgres, postgres::PgArguments, query::Query};

#[derive(Default)]
pub(super) struct StoredValue {
    text: Option<String>,
    pub reference: Option<i64>,
    term: Option<i64>,
    json: Option<String>,
    integers: Option<Vec<Option<String>>>,
    reals: Option<Vec<Option<String>>>,
    strings: Option<Vec<Option<String>>>,
    timestamps: Option<Vec<Option<String>>>,
}
impl StoredValue {
    pub fn bind<'q>(
        &'q self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.text.as_deref())
            .bind(self.reference)
            .bind(self.term)
            .bind(self.json.as_deref())
            .bind(self.integers.as_deref())
            .bind(self.reals.as_deref())
            .bind(self.strings.as_deref())
            .bind(self.timestamps.as_deref())
    }
    pub async fn encode_in(
        connection: &mut PgConnection,
        value: &PropertyValue,
    ) -> Result<Vec<Self>, MutationError> {
        if value.values.is_empty() || value.values.len() > 4096 {
            return Err(MutationError::Invalid);
        }
        if value.multiplicity == Multiplicity::OrderedArray {
            let values = value
                .values
                .iter()
                .map(|v| match v {
                    ScalarValue::Null => Ok(None),
                    ScalarValue::Integer(s) if value.native_datatype == "ARRAY_INTEGER" => {
                        Ok(Some(s.clone()))
                    }
                    ScalarValue::Real(s) if value.native_datatype == "ARRAY_REAL" => {
                        Ok(Some(s.clone()))
                    }
                    ScalarValue::Text(s) if value.native_datatype == "ARRAY_STRING" => {
                        Ok(Some(s.clone()))
                    }
                    ScalarValue::Timestamp(s) if value.native_datatype == "ARRAY_TIMESTAMP" => {
                        Ok(Some(s.clone()))
                    }
                    _ => Err(MutationError::Invalid),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut stored = Self::default();
            match value.native_datatype.as_str() {
                "ARRAY_INTEGER" => stored.integers = Some(values),
                "ARRAY_REAL" => stored.reals = Some(values),
                "ARRAY_STRING" => stored.strings = Some(values),
                "ARRAY_TIMESTAMP" => stored.timestamps = Some(values),
                _ => return Err(MutationError::Unsupported),
            }
            return Ok(vec![stored]);
        }
        if value.multiplicity == Multiplicity::Single && value.values.len() != 1 {
            return Err(MutationError::Invalid);
        }
        let mut output = Vec::with_capacity(value.values.len());
        for scalar in &value.values {
            let mut stored = Self::default();
            match scalar {
                ScalarValue::Text(s)
                | ScalarValue::MultilineText(s)
                | ScalarValue::Integer(s)
                | ScalarValue::Real(s)
                | ScalarValue::Date(s)
                | ScalarValue::Timestamp(s)
                | ScalarValue::Hyperlink(s)
                | ScalarValue::Xml(s) => stored.text = Some(s.clone()),
                ScalarValue::Boolean(v) => stored.text = Some(v.to_string()),
                ScalarValue::Json(s) => stored.json = Some(s.clone()),
                ScalarValue::Object(id) => {
                    stored.reference = Some(
                        sqlx::query_scalar(
                            "SELECT id FROM samples_all WHERE perm_id=$1 AND del_id IS NULL",
                        )
                        .bind(id)
                        .fetch_optional(&mut *connection)
                        .await
                        .map_err(database_error)?
                        .ok_or(MutationError::Changed)?,
                    );
                }
                ScalarValue::Vocabulary {
                    vocabulary_code,
                    term_code,
                } => {
                    stored.term=Some(sqlx::query_scalar("SELECT t.id FROM controlled_vocabulary_terms t JOIN controlled_vocabularies v ON v.id=t.covo_id WHERE (CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END)=$1 AND t.code=$2")
                        .bind(vocabulary_code).bind(term_code).fetch_optional(&mut *connection).await.map_err(database_error)?.ok_or(MutationError::Changed)?);
                }
                ScalarValue::Null => return Err(MutationError::Invalid),
            }
            output.push(stored);
        }
        Ok(output)
    }
}
