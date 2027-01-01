.PHONY: check fmt-check lint test audit secrets-check clean

check: fmt-check lint test secrets-check

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets --locked -- -D warnings

test:
	cargo test --workspace --locked

audit:
	cargo audit

secrets-check:
	bash scripts/secrets-check.sh

clean:
	cargo clean
