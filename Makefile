SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c
export BASH_ENV := $(CURDIR)/dev/environment.sh

ifneq ($(wildcard $(CURDIR)/.cache/cargo/bin/rustup),)
export RUSTUP_HOME := $(CURDIR)/.cache/rustup
export CARGO_HOME := $(CURDIR)/.cache/cargo
export PATH := $(CARGO_HOME)/bin:$(PATH)
endif
export UV_CACHE_DIR ?= $(CURDIR)/.cache/uv
WASM_TOOLS ?= $(CURDIR)/.cache/wasm-tools

.PHONY: help setup format format-check lint lint-core typecheck test-unit test-integration check check-core build-ui architecture contract-check

help:
	@echo 'setup          Install locked Python development dependencies'
	@echo 'format         Format Rust and Python sources'
	@echo 'check          Required full formatting, lint, type and unit checks (needs desktop libraries)'
	@echo 'check-core     Server/tooling checks without the desktop native dependencies'
	@echo 'test-standalone  Installed server on private PostgreSQL 18 clusters (PG18_TEST_BIN)'
	@echo 'test-integration  Run external-service tests; missing fixtures fail explicitly'
	@echo 'build-ui       Build and stage the shared WASM UI for Tauri'

setup:
	uv sync --frozen --all-packages --group dev

format:
	cargo fmt --all
	uv run --frozen ruff format python tools tests examples

format-check:
	cargo fmt --all -- --check
	uv run --frozen ruff format --check python tools tests examples

lint: build-ui
	cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
	uv run --frozen ruff check python tools tests examples

lint-core:
	cargo clippy --locked --workspace --exclude openmis-desktop --all-targets --all-features -- -D warnings
	uv run --frozen ruff check python tools tests examples

typecheck:
	uv run --frozen mypy
	uv run --frozen mypy --strict examples/python

test-unit:
	cargo test --locked -p openmis-client --all-features --test sdk-contract
	cargo test --locked --workspace --exclude openmis-desktop --lib --bins
	cargo test --locked -p xtask --test commands
	cargo test --locked -p xtask --test load-workload
	cargo test --locked -p xtask --test architecture
	cargo test --locked -p xtask --test editor-candidates
	cargo test --locked -p xtask --test search-contracts wire_
	cargo test --locked -p xtask --test transfer-contracts wire_
	cargo test --locked -p openmis-domain --test search-rules
	cargo test --locked -p openmis-domain --test file-rules
	cargo test --locked -p openmis-domain --test transfer-rules
	cargo test --locked -p openmis-compatibility --test afs-rules
	cargo test --locked -p openmis-compatibility --test afs-plans
	cargo test --locked -p xtask --test bundle-semantics
	cargo test --locked -p xtask --test process-domain
	cargo test --locked -p xtask --test model-preview-domain
	cargo test --locked -p openmis-compatibility --test model-projection
	cargo test --locked -p openmis-contracts --test wire_values
	cargo test --locked -p openmis-compatibility --test mutation-permissions
	cargo test --locked -p openmis-compatibility --test property-rows
	cargo test --locked -p openmis-compatibility --test relation-rules
	cargo test --locked -p openmis-compatibility --test lifecycle-rules
	cargo test --locked -p openmis-compatibility --test lifecycle-graph
	cargo test --locked -p openmis-compatibility --test storage-layout
	cargo test --locked -p openmis-compatibility --test assessment
	cargo test --locked -p openmis-compatibility --test bam-behaviors
	cargo test --locked -p openmis-server --test configuration
	cargo test --locked -p openmis-server --test catalog
	cargo test --locked -p openmis-server --test reviewed_catalog
	cargo test --locked -p openmis-server --test proposal_domain
	cargo test --locked -p openmis-server --test review_authority
	cargo test --locked -p openmis-server --test github_review
	cargo test --locked -p openmis-server --test review_package
	cargo test --locked -p openmis-server --test auth
	cargo test --locked -p openmis-server --test ui-assets
	cargo test --locked -p openmis-ui --test foundation
	cargo test --locked -p openmis-ui --test form-view-models
	uv run --frozen pytest -q -m 'not integration'

test-integration:
	cargo test --locked -p xtask --test sdk-parity -- --test-threads=1
	cargo test --locked -p xtask --test access-administration -- --test-threads=1
	cargo test --locked -p xtask --test access-ui -- --test-threads=1
	cargo test --locked -p xtask --test full-bam-semantics
	cargo test --locked -p openmis-compatibility --test bam-native-validation
	cargo test --locked -p xtask --test native-compatibility -- --test-threads=1
	cargo test --locked -p xtask --test metadata-models -- --test-threads=1
	cargo test --locked -p xtask --test steward-process-ui -- --test-threads=1
	cargo test --locked -p xtask --test record-forms -- --test-threads=1
	cargo test --locked -p xtask --test search-contracts -- --test-threads=1
	cargo test --locked -p xtask --test transfer-contracts -- --test-threads=1
	cargo test --locked -p xtask --test file-compatibility -- --test-threads=1
	cargo test --locked -p xtask --test file-recovery -- --test-threads=1
	cargo test --locked -p xtask --test search-files-ui -- --test-threads=1
	cargo test --locked -p xtask --test collaboration -- --test-threads=1
	cargo test --locked -p xtask --test collaboration-ui -- --test-threads=1
	cargo test --locked -p xtask --test public-recovery -- --test-threads=1
	cargo test --locked -p xtask --test replica-recovery -- --test-threads=1
	cargo test --locked -p xtask --test recovery -- --test-threads=1
	cargo test --locked -p openmis-server --test integration
	cargo test --locked -p openmis-server --test providers
	cargo test --locked -p openmis-server --test auth-http
	cargo test --locked -p openmis-server --test native-dispatch
	cargo test --locked -p openmis-compatibility --test access
	cargo test --locked -p openmis-compatibility --test organization
	cargo test --locked -p openmis-compatibility --test research
	cargo test --locked -p openmis-compatibility --test datasets
	cargo test --locked -p openmis-compatibility --test definitions
	cargo test --locked -p openmis-compatibility --test behaviors
	cargo test --locked -p openmis-compatibility --test records
	cargo test --locked -p openmis-compatibility --test collaboration-preconditions -- --test-threads=1
	cargo test --locked -p openmis-compatibility --test relations
	cargo test --locked -p openmis-compatibility --test history
	cargo test --locked -p openmis-compatibility --test storage-catalog
	cargo test --locked -p openmis-compatibility --test assessment-catalog
	cargo test --locked -p openmis-compatibility --test identifiers
	cargo test --locked -p openmis-coordination --test control
	cargo test --locked -p openmis-coordination --test catalog
	cargo test --locked -p openmis-coordination --test search_projection
	cargo test --locked -p openmis-server --test search_projection
	cargo test --locked -p openmis-server --test search_http
	cargo test --locked -p openmis-server --test afs_native
	cargo test --locked -p openmis-server --test physical_native
	cargo test --locked -p openmis-server --test afs_publication
	cargo test --locked -p openmis-server --test afs_transfers
	cargo test --locked -p openmis-server --test file_extensions
	cargo test --locked -p openmis-server --test transfers
	cargo test --locked -p openmis-server --test chunks
	cargo test --locked -p openmis-server --test processes
	cargo test --locked -p openmis-server --test process_http
	cargo test --locked -p openmis-server --test proposals
	cargo test --locked -p openmis-server --test proposal_http
	cargo test --locked -p openmis-server --test full_bam_proposal_http
	cargo test --locked -p openmis-server --test full_bam_proposal
	cargo test --locked -p openmis-server --test model_previews
	cargo test --locked -p openmis-server --test full_bam_native_preview
	cargo test --locked -p openmis-server --test model_activation -- --test-threads=1
	cargo test --locked -p openmis-server --test model_reads
	cargo test --locked -p openmis-server --test model_http
	cargo test --locked -p openmis-server --test full_bam_catalog
	cargo test --locked -p openmis-server --test catalog_distribution
	cargo test --locked -p openmis-compatibility --test model-native-preview
	cargo test --locked -p openmis-compatibility --test model-native-writes
	cargo test --locked -p openmis-coordination --test sessions
	cargo test --locked -p openmis-coordination --test operations -- --test-threads=1
	cargo test --locked -p openmis-coordination --test participants
	cargo test --locked -p openmis-coordination --test fencing
	cargo build --locked -p openmis-coordination --example fencing_probe
	cargo test --locked -p openmis-coordination --test storage_fencing
	cargo test --locked -p openmis-coordination --test fencing_controller
	cargo test --locked -p openmis-coordination --test storage_participant
	cargo test --locked -p openmis-coordination --test transfer_cleanup
	cargo test --locked -p openmis-coordination --test file_identities
	cargo test --locked -p openmis-coordination --test coordinator
	cargo test --locked -p openmis-coordination --test fenced_recovery
	cargo test --locked -p openmis-coordination --test publication
	cargo test --locked -p openmis-coordination --test native_files
	cargo test --locked -p openmis-coordination --test canonical_reads
	cargo test --locked -p openmis-coordination --test native_organization
	cargo test --locked -p openmis-coordination --test native_access
	cargo test --locked -p openmis-compatibility --test property-storage
	cargo test --locked -p openmis-compatibility --test lifecycle-values
	cargo test --locked -p openmis-compatibility --test lifecycle-storage
	cargo test --locked -p openmis-coordination --test jobs
	cargo test --locked -p openmis-coordination --test cursors
	cargo test --locked -p openmis-coordination --test handover
	cargo test --locked -p openmis-coordination --test handover_physical
	cargo test --locked -p openmis-coordination --test job_recovery
	cargo test --locked -p openmis-coordination --test cancellation
	cargo test --locked -p openmis-coordination --test operation_queries
	cargo test --locked -p openmis-server --test worker
	uv run --frozen pytest -q -m integration

.PHONY: wasm-bindgen
wasm-bindgen:
	cargo install wasm-bindgen-cli --version 0.2.131 --locked --root "$(WASM_TOOLS)"

# Tauri embeds the complete frontend during macro expansion, including in Clippy.
build-ui: wasm-bindgen
	python3 tools/build_ui.py --wasm-bindgen "$(WASM_TOOLS)/bin/wasm-bindgen" --desktop

architecture:
	cargo run --locked -p xtask -- architecture check --root "$(CURDIR)"

contract-check:
	uv run --frozen python tools/generate_sdk_reference.py --check
	uv run --frozen python tools/generate_sdk_driver.py --check
	cargo run --locked -p xtask -- contract validate --scope schemas --root "$(CURDIR)"

check: format-check architecture contract-check lint typecheck test-unit
	cargo test --locked -p openmis-desktop

check-core: format-check architecture contract-check lint-core typecheck test-unit


.PHONY: test-standalone
test-standalone:
	@test -x "$(PG18_TEST_BIN)/initdb" && test -x "$(PG18_TEST_BIN)/pg_ctl" && test -x "$(PG18_TEST_BIN)/psql" || { echo 'Set PG18_TEST_BIN to a PostgreSQL 18 bin directory' >&2; exit 1; }
	cargo test --locked -p openmis-server --test standalone -- --test-threads=2
