//! Typed serialization over the independent checked-in wire corpus.
use openmis_contracts::{Wire, bundle, dto};
use serde_json::Value;
fn roundtrip<T: Wire>(text: &str) -> Result<Value, openmis_contracts::problem::WireError> {
    let value = T::from_json(text)?;
    Ok(serde_json::from_str(&value.to_json()?).unwrap())
}
#[test]
fn every_typed_dto_preserves_the_wire_corpus() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("wire-cases.json")).unwrap();
    for case in cases {
        let schema = case["schema"].as_str().unwrap();
        let text = case["value"].to_string();
        let result = match schema {
            "openapi.json#/components/schemas/Id" => roundtrip::<dto::Id>(&text),
            "openapi.json#/components/schemas/Revision" => roundtrip::<dto::Revision>(&text),
            "openapi.json#/components/schemas/IntegerString" => {
                roundtrip::<dto::IntegerString>(&text)
            }
            "openapi.json#/components/schemas/UnsignedString" => {
                roundtrip::<dto::UnsignedString>(&text)
            }
            "openapi.json#/components/schemas/DecimalString" => {
                roundtrip::<dto::DecimalString>(&text)
            }
            "openapi.json#/components/schemas/RealString" => roundtrip::<dto::RealString>(&text),
            "openapi.json#/components/schemas/Timestamp" => roundtrip::<dto::Timestamp>(&text),
            "openapi.json#/components/schemas/JsonText" => roundtrip::<dto::JsonText>(&text),
            "openapi.json#/components/schemas/EntityKind" => roundtrip::<dto::EntityKind>(&text),
            "openapi.json#/components/schemas/EntityRef" => roundtrip::<dto::EntityRef>(&text),
            "openapi.json#/components/schemas/Placement" => roundtrip::<dto::Placement>(&text),
            "openapi.json#/components/schemas/ScalarValue" => roundtrip::<dto::ScalarValue>(&text),
            "openapi.json#/components/schemas/PropertyValue" => {
                roundtrip::<dto::PropertyValue>(&text)
            }
            "openapi.json#/components/schemas/Properties" => roundtrip::<dto::Properties>(&text),
            "openapi.json#/components/schemas/Attribution" => roundtrip::<dto::Attribution>(&text),
            "openapi.json#/components/schemas/Entity" => roundtrip::<dto::Entity>(&text),
            "openapi.json#/components/schemas/CreateEntityRequest" => {
                roundtrip::<dto::CreateEntityRequest>(&text)
            }
            "openapi.json#/components/schemas/UpdateEntityRequest" => {
                roundtrip::<dto::UpdateEntityRequest>(&text)
            }
            "openapi.json#/components/schemas/RestoreEntityRequest" => {
                roundtrip::<dto::RestoreEntityRequest>(&text)
            }
            "openapi.json#/components/schemas/LifecycleRequest" => {
                roundtrip::<dto::LifecycleRequest>(&text)
            }
            "openapi.json#/components/schemas/RelationKind" => {
                roundtrip::<dto::RelationKind>(&text)
            }
            "openapi.json#/components/schemas/Relation" => roundtrip::<dto::Relation>(&text),
            "openapi.json#/components/schemas/CreateRelationRequest" => {
                roundtrip::<dto::CreateRelationRequest>(&text)
            }
            "openapi.json#/components/schemas/HistoryEntry" => {
                roundtrip::<dto::HistoryEntry>(&text)
            }
            "openapi.json#/components/schemas/FieldError" => roundtrip::<dto::FieldError>(&text),
            "openapi.json#/components/schemas/Problem" => roundtrip::<dto::Problem>(&text),
            "openapi.json#/components/schemas/PageInfo" => roundtrip::<dto::PageInfo>(&text),
            "openapi.json#/components/schemas/EntityPage" => roundtrip::<dto::EntityPage>(&text),
            "openapi.json#/components/schemas/RelationPage" => {
                roundtrip::<dto::RelationPage>(&text)
            }
            "openapi.json#/components/schemas/HistoryPage" => roundtrip::<dto::HistoryPage>(&text),
            "openapi.json#/components/schemas/PropertyDefinition" => {
                roundtrip::<dto::PropertyDefinition>(&text)
            }
            "openapi.json#/components/schemas/PropertyAssignment" => {
                roundtrip::<dto::PropertyAssignment>(&text)
            }
            "openapi.json#/components/schemas/EntityType" => roundtrip::<dto::EntityType>(&text),
            "openapi.json#/components/schemas/Vocabulary" => roundtrip::<dto::Vocabulary>(&text),
            "openapi.json#/components/schemas/VocabularyTerm" => {
                roundtrip::<dto::VocabularyTerm>(&text)
            }
            "openapi.json#/components/schemas/TypePage" => roundtrip::<dto::TypePage>(&text),
            "openapi.json#/components/schemas/PropertyDefinitionPage" => {
                roundtrip::<dto::PropertyDefinitionPage>(&text)
            }
            "openapi.json#/components/schemas/VocabularyPage" => {
                roundtrip::<dto::VocabularyPage>(&text)
            }
            "openapi.json#/components/schemas/VocabularyTermPage" => {
                roundtrip::<dto::VocabularyTermPage>(&text)
            }
            "openapi.json#/components/schemas/ModelBundle" => roundtrip::<dto::ModelBundle>(&text),
            "openapi.json#/components/schemas/InstalledModel" => {
                roundtrip::<dto::InstalledModel>(&text)
            }
            "openapi.json#/components/schemas/ModelChange" => roundtrip::<dto::ModelChange>(&text),
            "openapi.json#/components/schemas/ModelPreview" => {
                roundtrip::<dto::ModelPreview>(&text)
            }
            "openapi.json#/components/schemas/PreviewModelRequest" => {
                roundtrip::<dto::PreviewModelRequest>(&text)
            }
            "openapi.json#/components/schemas/ApplyModelPreviewRequest" => {
                roundtrip::<dto::ApplyModelPreviewRequest>(&text)
            }
            "openapi.json#/components/schemas/ModelApplication" => {
                roundtrip::<dto::ModelApplication>(&text)
            }
            "openapi.json#/components/schemas/ModelPage" => roundtrip::<dto::ModelPage>(&text),
            "openapi.json#/components/schemas/ModelApplicationPage" => {
                roundtrip::<dto::ModelApplicationPage>(&text)
            }
            "openapi.json#/components/schemas/Identity" => roundtrip::<dto::Identity>(&text),
            "openapi.json#/components/schemas/CreateIdentityRequest" => {
                roundtrip::<dto::CreateIdentityRequest>(&text)
            }
            "openapi.json#/components/schemas/UpdateIdentityRequest" => {
                roundtrip::<dto::UpdateIdentityRequest>(&text)
            }
            "openapi.json#/components/schemas/Group" => roundtrip::<dto::Group>(&text),
            "openapi.json#/components/schemas/GroupRequest" => {
                roundtrip::<dto::GroupRequest>(&text)
            }
            "openapi.json#/components/schemas/GroupPatch" => roundtrip::<dto::GroupPatch>(&text),
            "openapi.json#/components/schemas/Membership" => roundtrip::<dto::Membership>(&text),
            "openapi.json#/components/schemas/CreateMembershipRequest" => {
                roundtrip::<dto::CreateMembershipRequest>(&text)
            }
            "openapi.json#/components/schemas/Subject" => roundtrip::<dto::Subject>(&text),
            "openapi.json#/components/schemas/AccessScope" => roundtrip::<dto::AccessScope>(&text),
            "openapi.json#/components/schemas/Grant" => roundtrip::<dto::Grant>(&text),
            "openapi.json#/components/schemas/CreateGrantRequest" => {
                roundtrip::<dto::CreateGrantRequest>(&text)
            }
            "openapi.json#/components/schemas/RoleDefinition" => {
                roundtrip::<dto::RoleDefinition>(&text)
            }
            "openapi.json#/components/schemas/IdentityPage" => {
                roundtrip::<dto::IdentityPage>(&text)
            }
            "openapi.json#/components/schemas/GroupPage" => roundtrip::<dto::GroupPage>(&text),
            "openapi.json#/components/schemas/MembershipPage" => {
                roundtrip::<dto::MembershipPage>(&text)
            }
            "openapi.json#/components/schemas/GrantPage" => roundtrip::<dto::GrantPage>(&text),
            "openapi.json#/components/schemas/RolePage" => roundtrip::<dto::RolePage>(&text),
            "openapi.json#/components/schemas/AuthProvider" => {
                roundtrip::<dto::AuthProvider>(&text)
            }
            "openapi.json#/components/schemas/AuthProviderList" => {
                roundtrip::<dto::AuthProviderList>(&text)
            }
            "openapi.json#/components/schemas/Session" => roundtrip::<dto::Session>(&text),
            "openapi.json#/components/schemas/LoginChallenge" => {
                roundtrip::<dto::LoginChallenge>(&text)
            }
            "openapi.json#/components/schemas/CreateSessionRequest" => {
                roundtrip::<dto::CreateSessionRequest>(&text)
            }
            "openapi.json#/components/schemas/CompleteSessionRequest" => {
                roundtrip::<dto::CompleteSessionRequest>(&text)
            }
            "openapi.json#/components/schemas/SessionInitiation" => {
                roundtrip::<dto::SessionInitiation>(&text)
            }
            "openapi.json#/components/schemas/CompatibilityIssue" => {
                roundtrip::<dto::CompatibilityIssue>(&text)
            }
            "openapi.json#/components/schemas/CompatibilityReport" => {
                roundtrip::<dto::CompatibilityReport>(&text)
            }
            "openapi.json#/components/schemas/CompatibilityAssessmentRequest" => {
                roundtrip::<dto::CompatibilityAssessmentRequest>(&text)
            }
            "openapi.json#/components/schemas/Handover" => roundtrip::<dto::Handover>(&text),
            "openapi.json#/components/schemas/CreateHandoverRequest" => {
                roundtrip::<dto::CreateHandoverRequest>(&text)
            }
            "openapi.json#/components/schemas/HandoverEvidence" => {
                roundtrip::<dto::HandoverEvidence>(&text)
            }
            "openapi.json#/components/schemas/UpdateHandoverRequest" => {
                roundtrip::<dto::UpdateHandoverRequest>(&text)
            }
            "openapi.json#/components/schemas/CompatibilityProfileSummary" => {
                roundtrip::<dto::CompatibilityProfileSummary>(&text)
            }
            "openapi.json#/components/schemas/Capabilities" => {
                roundtrip::<dto::Capabilities>(&text)
            }
            "openapi.json#/components/schemas/DatasetFile" => roundtrip::<dto::DatasetFile>(&text),
            "openapi.json#/components/schemas/EntityFile" => roundtrip::<dto::EntityFile>(&text),
            "openapi.json#/components/schemas/CreateDirectoryRequest" => {
                roundtrip::<dto::CreateDirectoryRequest>(&text)
            }
            "openapi.json#/components/schemas/UpdateEntityFileRequest" => {
                roundtrip::<dto::UpdateEntityFileRequest>(&text)
            }
            "openapi.json#/components/schemas/MoveCopyFileRequest" => {
                roundtrip::<dto::MoveCopyFileRequest>(&text)
            }
            "openapi.json#/components/schemas/RestoreFileRequest" => {
                roundtrip::<dto::RestoreFileRequest>(&text)
            }
            "openapi.json#/components/schemas/Snapshot" => roundtrip::<dto::Snapshot>(&text),
            "openapi.json#/components/schemas/CreateSnapshotRequest" => {
                roundtrip::<dto::CreateSnapshotRequest>(&text)
            }
            "openapi.json#/components/schemas/SnapshotEntry" => {
                roundtrip::<dto::SnapshotEntry>(&text)
            }
            "openapi.json#/components/schemas/DatasetStorageView" => {
                roundtrip::<dto::DatasetStorageView>(&text)
            }
            "openapi.json#/components/schemas/DatasetFilePage" => {
                roundtrip::<dto::DatasetFilePage>(&text)
            }
            "openapi.json#/components/schemas/EntityFilePage" => {
                roundtrip::<dto::EntityFilePage>(&text)
            }
            "openapi.json#/components/schemas/SnapshotPage" => {
                roundtrip::<dto::SnapshotPage>(&text)
            }
            "openapi.json#/components/schemas/SnapshotEntryPage" => {
                roundtrip::<dto::SnapshotEntryPage>(&text)
            }
            "openapi.json#/components/schemas/TransferTarget" => {
                roundtrip::<dto::TransferTarget>(&text)
            }
            "openapi.json#/components/schemas/TransferFileInput" => {
                roundtrip::<dto::TransferFileInput>(&text)
            }
            "openapi.json#/components/schemas/TransferFile" => {
                roundtrip::<dto::TransferFile>(&text)
            }
            "openapi.json#/components/schemas/CreateTransferRequest" => {
                roundtrip::<dto::CreateTransferRequest>(&text)
            }
            "openapi.json#/components/schemas/Transfer" => roundtrip::<dto::Transfer>(&text),
            "openapi.json#/components/schemas/TransferChunk" => {
                roundtrip::<dto::TransferChunk>(&text)
            }
            "openapi.json#/components/schemas/TransferChunkPage" => {
                roundtrip::<dto::TransferChunkPage>(&text)
            }
            "openapi.json#/components/schemas/FinalizeTransferRequest" => {
                roundtrip::<dto::FinalizeTransferRequest>(&text)
            }
            "openapi.json#/components/schemas/DeletionResult" => {
                roundtrip::<dto::DeletionResult>(&text)
            }
            "openapi.json#/components/schemas/OperationState" => {
                roundtrip::<dto::OperationState>(&text)
            }
            "openapi.json#/components/schemas/OperationStatusResult" => {
                roundtrip::<dto::OperationStatusResult>(&text)
            }
            "openapi.json#/components/schemas/OperationResult" => {
                roundtrip::<dto::OperationResult>(&text)
            }
            "openapi.json#/components/schemas/Operation" => roundtrip::<dto::Operation>(&text),
            "openapi.json#/components/schemas/OperationPage" => {
                roundtrip::<dto::OperationPage>(&text)
            }
            "openapi.json#/components/schemas/CancelOperationRequest" => {
                roundtrip::<dto::CancelOperationRequest>(&text)
            }
            "openapi.json#/components/schemas/Health" => roundtrip::<dto::Health>(&text),
            "openapi.json#/components/schemas/TypedFilter" => roundtrip::<dto::TypedFilter>(&text),
            "openapi.json#/components/schemas/FilterExpression" => {
                roundtrip::<dto::FilterExpression>(&text)
            }
            "openapi.json#/components/schemas/SearchRequest" => {
                roundtrip::<dto::SearchRequest>(&text)
            }
            "openapi.json#/components/schemas/SchemaCatalogEntry" => {
                roundtrip::<dto::SchemaCatalogEntry>(&text)
            }
            "openapi.json#/components/schemas/SchemaCatalogPage" => {
                roundtrip::<dto::SchemaCatalogPage>(&text)
            }
            "openapi.json#/components/schemas/ProcessTypeRef" => {
                roundtrip::<dto::ProcessTypeRef>(&text)
            }
            "openapi.json#/components/schemas/ProcessPropertyRef" => {
                roundtrip::<dto::ProcessPropertyRef>(&text)
            }
            "openapi.json#/components/schemas/ProcessStep" => roundtrip::<dto::ProcessStep>(&text),
            "openapi.json#/components/schemas/ProcessDraftRequest" => {
                roundtrip::<dto::ProcessDraftRequest>(&text)
            }
            "openapi.json#/components/schemas/ProcessSubmissionContext" => {
                roundtrip::<dto::ProcessSubmissionContext>(&text)
            }
            "openapi.json#/components/schemas/ProcessDefinition" => {
                roundtrip::<dto::ProcessDefinition>(&text)
            }
            "openapi.json#/components/schemas/ProcessPage" => roundtrip::<dto::ProcessPage>(&text),
            "openapi.json#/components/schemas/PublishProcessRequest" => {
                roundtrip::<dto::PublishProcessRequest>(&text)
            }
            "openapi.json#/components/schemas/SchemaProposalDraftRequest" => {
                roundtrip::<dto::SchemaProposalDraftRequest>(&text)
            }
            "openapi.json#/components/schemas/SchemaReviewEvidence" => {
                roundtrip::<dto::SchemaReviewEvidence>(&text)
            }
            "openapi.json#/components/schemas/SchemaProposal" => {
                roundtrip::<dto::SchemaProposal>(&text)
            }
            "openapi.json#/components/schemas/SchemaProposalPage" => {
                roundtrip::<dto::SchemaProposalPage>(&text)
            }
            "openapi.json#/components/schemas/SchemaReviewPackage" => {
                roundtrip::<dto::SchemaReviewPackage>(&text)
            }
            "openapi.json#/components/schemas/CheckSchemaReviewRequest" => {
                roundtrip::<dto::CheckSchemaReviewRequest>(&text)
            }
            "openapi.json#/components/schemas/ApprovedSchemaSource" => {
                roundtrip::<dto::ApprovedSchemaSource>(&text)
            }
            "openapi.json#/components/schemas/SchemaCatalogRelease" => {
                roundtrip::<dto::SchemaCatalogRelease>(&text)
            }
            "model-bundle.schema.json#/$defs/Identifier" => roundtrip::<bundle::Identifier>(&text),
            "model-bundle.schema.json#/$defs/Namespace" => roundtrip::<bundle::Namespace>(&text),
            "model-bundle.schema.json#/$defs/Code" => roundtrip::<bundle::Code>(&text),
            "model-bundle.schema.json#/$defs/RelativePath" => {
                roundtrip::<bundle::RelativePath>(&text)
            }
            "model-bundle.schema.json#/$defs/Capability" => roundtrip::<bundle::Capability>(&text),
            "model-bundle.schema.json#/$defs/Commit" => roundtrip::<bundle::Commit>(&text),
            "model-bundle.schema.json#/$defs/Digest" => roundtrip::<bundle::Digest>(&text),
            "model-bundle.schema.json#/$defs/LocalizedText" => {
                roundtrip::<bundle::LocalizedText>(&text)
            }
            "model-bundle.schema.json#/$defs/LocalizedLabel" => {
                roundtrip::<bundle::LocalizedLabel>(&text)
            }
            "model-bundle.schema.json#/$defs/SourceLocation" => {
                roundtrip::<bundle::SourceLocation>(&text)
            }
            "model-bundle.schema.json#/$defs/DefinitionRef" => {
                roundtrip::<bundle::DefinitionRef>(&text)
            }
            "model-bundle.schema.json#/$defs/EntityTypeRef" => {
                roundtrip::<bundle::EntityTypeRef>(&text)
            }
            "model-bundle.schema.json#/$defs/RawMetadata" => {
                roundtrip::<bundle::RawMetadata>(&text)
            }
            "model-bundle.schema.json#/$defs/Package" => roundtrip::<bundle::Package>(&text),
            "model-bundle.schema.json#/$defs/Provenance" => roundtrip::<bundle::Provenance>(&text),
            "model-bundle.schema.json#/$defs/Dependency" => roundtrip::<bundle::Dependency>(&text),
            "model-bundle.schema.json#/$defs/SourceCounts" => {
                roundtrip::<bundle::SourceCounts>(&text)
            }
            "model-bundle.schema.json#/$defs/NormalizedCounts" => {
                roundtrip::<bundle::NormalizedCounts>(&text)
            }
            "model-bundle.schema.json#/$defs/InventoryMapping" => {
                roundtrip::<bundle::InventoryMapping>(&text)
            }
            "model-bundle.schema.json#/$defs/Inventory" => roundtrip::<bundle::Inventory>(&text),
            "model-bundle.schema.json#/$defs/NativeConstraint" => {
                roundtrip::<bundle::NativeConstraint>(&text)
            }
            "model-bundle.schema.json#/$defs/Multiplicity" => {
                roundtrip::<bundle::Multiplicity>(&text)
            }
            "model-bundle.schema.json#/$defs/Units" => roundtrip::<bundle::Units>(&text),
            "model-bundle.schema.json#/$defs/Ancestry" => roundtrip::<bundle::Ancestry>(&text),
            "model-bundle.schema.json#/$defs/EntityType" => roundtrip::<bundle::EntityType>(&text),
            "model-bundle.schema.json#/$defs/PropertyDefinition" => {
                roundtrip::<bundle::PropertyDefinition>(&text)
            }
            "model-bundle.schema.json#/$defs/PropertyAssignment" => {
                roundtrip::<bundle::PropertyAssignment>(&text)
            }
            "model-bundle.schema.json#/$defs/Vocabulary" => roundtrip::<bundle::Vocabulary>(&text),
            "model-bundle.schema.json#/$defs/VocabularyTerm" => {
                roundtrip::<bundle::VocabularyTerm>(&text)
            }
            "model-bundle.schema.json#/$defs/BehaviorReference" => {
                roundtrip::<bundle::BehaviorReference>(&text)
            }
            "model-bundle.schema.json" => roundtrip::<bundle::ModelBundle>(&text),
            "model-bundle.schema.json#/$defs/JsonValue" => openmis_contracts::decode(schema, &text),
            _ => panic!("Unregistered typed schema {schema}"),
        };
        if case["valid"] == true {
            assert_eq!(
                result.unwrap_or_else(|e| panic!("{}: {e}", case["name"])),
                case["value"],
                "{}",
                case["name"]
            );
        } else {
            assert!(result.is_err(), "Accepted negative case {}", case["name"]);
        }
    }
}
