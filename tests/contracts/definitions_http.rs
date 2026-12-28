use super::*;

#[tokio::test]
async fn native_definition_routes_preserve_guided_form_metadata_visibility_and_paging() {
    let fixture = oidc_fixture::Fixture::start().await;
    let db = isolated::create().await;
    let first = records::reader_app(&fixture, &db.store, false).await;
    let second = records::reader_app(&fixture, &db.store, false).await;
    let (status,_,bytes)=call(&first,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":"bearer","redirect_uri":oidc_fixture::REDIRECT}),&[("origin","https://research.example")]).await;
    assert_eq!(status, StatusCode::OK);
    let challenge: Value = serde_json::from_slice(&bytes).unwrap();
    let transient: Value =
        sqlx::query_scalar("SELECT transient FROM openmis_control.login_challenge WHERE id=$1")
            .bind(challenge["challenge_id"].as_str().unwrap())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    fixture.response(&serde_json::from_value(transient).unwrap(), "valid");
    let (status, _, bytes) = call(
        &first,
        "POST",
        "/auth/sessions/complete",
        completion(&challenge),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    let bearer = format!("Bearer {}", session["access_token"].as_str().unwrap());
    let auth = [("authorization", bearer.as_str())];
    let (status, headers, bytes) = call(
        &first,
        "GET",
        "/types/objects/OM_FIXTURE_RECORD",
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    let record = dto::EntityType::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(record.code, "OM_FIXTURE_RECORD");
    assert_eq!(headers["etag"], format!("\"{}\"", record.revision.0));
    assert!(
        record.ancestry.is_empty(),
        "Native type groups are not schema ancestry"
    );
    assert!(
        record
            .assignments
            .iter()
            .any(|a| a.property_code == "OM_FIXTURE_VARCHAR")
    );
    assert!(
        record
            .assignments
            .iter()
            .any(|a| a.property_code == "OM_FIXTURE_INTEGER")
    );
    let native = pool("LEGACY_REJECTION_TEST").await;
    let assignments:Vec<(String,bool,i64,bool,bool)>=sqlx::query_as("SELECT p.code,a.is_mandatory,a.ordinal,a.is_shown_edit,a.is_displayed FROM sample_type_property_types a JOIN sample_types t ON t.id=a.saty_id JOIN property_types p ON p.id=a.prty_id WHERE t.code='OM_FIXTURE_RECORD' AND NOT p.is_managed_internally ORDER BY a.ordinal")
        .fetch_all(&native).await.unwrap();
    assert_eq!(record.assignments.len(), assignments.len());
    for (actual, expected) in record.assignments.iter().zip(assignments) {
        assert_eq!(
            (
                &actual.property_code,
                actual.required,
                actual.ordinal.clone(),
                actual.editable,
                actual.visible
            ),
            (
                &expected.0,
                expected.1,
                openmis_contracts::values::Presence::Present(dto::UnsignedString(
                    expected.2.to_string()
                )),
                expected.3,
                expected.4
            )
        );
    }
    for (path, schema) in [
        ("/types/objects?limit=1", "TypePage"),
        ("/types/collections", "TypePage"),
        ("/types/datasets", "TypePage"),
        ("/property-definitions?limit=1", "PropertyDefinitionPage"),
        ("/vocabularies?limit=1", "VocabularyPage"),
    ] {
        let (status, headers, bytes) = call(&first, "GET", path, Value::Null, &auth).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers["cache-control"], "no-store");
        openmis_contracts::decode(
            &format!("openapi.json#/components/schemas/{schema}"),
            std::str::from_utf8(&bytes).unwrap(),
        )
        .unwrap();
        let page: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!page["items"].as_array().unwrap().is_empty());
        if let Some(cursor) = page["page"]["next_cursor"].as_str() {
            let route = path.split('?').next().unwrap();
            let resumed = format!("{route}?limit=1&cursor={cursor}");
            assert_eq!(
                call(&second, "GET", &resumed, Value::Null, &auth).await.0,
                StatusCode::OK
            );
            assert_eq!(
                call(
                    &second,
                    "GET",
                    &format!("{route}?limit=2&cursor={cursor}"),
                    Value::Null,
                    &auth
                )
                .await
                .0,
                StatusCode::BAD_REQUEST
            );
        }
    }
    let (status, _, bytes) = call(
        &first,
        "GET",
        "/property-definitions/OM_FIXTURE_INTEGER",
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let property =
        dto::PropertyDefinition::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(property.datatype, "INTEGER");
    let (_, _, bytes) = call(&first, "GET", "/vocabularies", Value::Null, &auth).await;
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    let code = page["items"][0]["code"].as_str().unwrap();
    for (path, schema) in [
        (format!("/vocabularies/{code}"), "Vocabulary"),
        (format!("/vocabularies/{code}/terms"), "VocabularyTermPage"),
    ] {
        let (status, _, bytes) = call(&first, "GET", &path, Value::Null, &auth).await;
        assert_eq!(status, StatusCode::OK);
        openmis_contracts::decode(
            &format!("openapi.json#/components/schemas/{schema}"),
            std::str::from_utf8(&bytes).unwrap(),
        )
        .unwrap();
    }
    for path in [
        "/types/datasets/FILES",
        "/types/objects/NO_SUCH_TYPE",
        "/property-definitions/NO_SUCH_PROPERTY",
        "/vocabularies/NO_SUCH_VOCABULARY",
        "/vocabularies/NO_SUCH_VOCABULARY/terms",
    ] {
        assert_eq!(
            call(&first, "GET", path, Value::Null, &auth).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        call(&first, "GET", "/types/objects", Value::Null, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &first,
            "GET",
            "/types/objects?limit=1&limit=2",
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &first,
            "GET",
            "/property-definitions?query=x",
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&first, "GET", "/types/spaces", Value::Null, &auth)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(
            &first,
            "POST",
            "/property-definitions",
            json!({"code":"UNSUPPORTED_WRITE"}),
            &auth
        )
        .await
        .0,
        StatusCode::METHOD_NOT_ALLOWED
    );
    let publication = openmis_coordination::publication::Publication::new(
        db.store.clone(),
        openmis_coordination::publication::ReadLimits {
            max_resources: 16,
            max_response_bytes: 8_388_608,
            max_active_reads: 2,
            max_wait: std::time::Duration::ZERO,
            poll_interval: std::time::Duration::from_millis(10),
            deadline: std::time::Duration::from_secs(5),
        },
    )
    .unwrap();
    let limited = openmis_compatibility::openbis_7_0::definitions::DefinitionReader::new(
        native.clone(),
        AccessDirectory::new(native.clone(), true),
        publication,
        openmis_compatibility::openbis_7_0::records::ReadSettings {
            max_page_size: 200,
            max_scan: 8192,
            max_native_bytes: 1024,
            deadline: std::time::Duration::from_secs(5),
        },
    )
    .unwrap();
    let principal = session["identity"]["id"].as_str().unwrap();
    assert!(
        matches!(
            limited
                .detail(
                    principal,
                    0,
                    openmis_compatibility::openbis_7_0::definitions::DefinitionQuery::Types(
                        openmis_compatibility::openbis_7_0::records::RecordKind::Objects
                    ),
                    "OM_FIXTURE_RECORD"
                )
                .await,
            Err(openmis_compatibility::openbis_7_0::records::ReadError::Capacity)
        ),
        "Nested definition bytes must be bounded before materialization"
    );
    let (_, _, bytes) = call(
        &first,
        "GET",
        "/property-definitions?limit=1",
        Value::Null,
        &auth,
    )
    .await;
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    let cursor = page["page"]["next_cursor"].as_str().unwrap();
    let resource = openmis_compatibility::openbis_7_0::records::DEFINITION_RESOURCE;
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES($1,1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1").bind(resource).execute(&db.admin).await.unwrap();
    let (status, _, bytes) = call(
        &second,
        "GET",
        &format!("/property-definitions?limit=1&cursor={cursor}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["code"],
        "stale_cursor"
    );
    let barrier = operations::seed(&db.store, principal, "public-definition-read-barrier").await;
    sqlx::query(
        "INSERT INTO openmis_control.publication_barrier(resource,operation_id) VALUES($1,$2)",
    )
    .bind(resource)
    .bind(barrier)
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        call(
            &first,
            "GET",
            "/types/objects/OM_FIXTURE_RECORD",
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    native.close().await;
}
