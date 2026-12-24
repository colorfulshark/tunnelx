.PHONY: check build integration package

check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo test --workspace --locked
	cargo check --workspace --locked

build:
	cargo build --workspace --locked

integration: build
	docker build -t tunnelx-test-sshd tests/openssh
	python3 tests/openssh/run.py

TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)
PACKAGE := tunnelx-linux-x86_64
DIST := $(TARGET_DIR)/dist

package:
	test "$$(uname -sm)" = "Linux x86_64"
	cargo build --workspace --release --locked
	mkdir -p "$(DIST)"
	tar --transform='s|^|$(PACKAGE)/|' --mode='go-w' -czf "$(DIST)/$(PACKAGE).tar.gz" README.md \
	    -C "$(abspath $(TARGET_DIR))/release" tunnelx tunnelxd \
	    -C "$(CURDIR)/packaging/linux" install.sh uninstall.sh provision.sh empty.toml example.toml tunnelx.service
	cd "$(DIST)" && sha256sum $(PACKAGE).tar.gz > $(PACKAGE).tar.gz.sha256

.PHONY: systemd-test
systemd-test: package
	tests/systemd/run.sh

.PHONY: desktop-check desktop-build desktop-integration
desktop-check: build
	python3 tests/desktop_ipc.py
	python3 tests/desktop_startup.py
	cargo clippy --locked -p tunnelx-daemon --features desktop-keyring --all-targets -- -D warnings
	cd apps/desktop && pnpm install --frozen-lockfile && pnpm lint && pnpm build && pnpm test
	cd apps/desktop/src-tauri && cargo fmt --all -- --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked

desktop-build:
	cargo build --locked --workspace --features tunnelx-daemon/desktop-keyring
	cd apps/desktop && pnpm install --frozen-lockfile && pnpm tauri build --debug --no-bundle

desktop-integration: desktop-build
	docker build -t tunnelx-test-sshd tests/openssh
	TUNNELX_GUI_TEST="$(CURDIR)/apps/desktop/src-tauri/target/debug/tunnelx-gui" xvfb-run -a -s "-screen 0 1320x880x24" python3 tests/openssh/run.py

.PHONY: release-check release-linux release-server release-desktop release-linux-test
release-check:
	python3 -m unittest discover -s tests/release
	tests/release/signing.sh
	python3 packaging/release/artifacts.py version

release-linux:
	python3 packaging/release/linux.py all --stage "$(TARGET_DIR)/release-stage"
	python3 packaging/release/artifacts.py verify --platform "linux-$$(uname -m)" "$(DIST)/release"

release-server:
	python3 packaging/release/linux.py server --arch "$(or $(ARCH),$(shell uname -m))" --output "$(DIST)/server-$(or $(ARCH),$(shell uname -m))"

release-desktop:
	python3 packaging/release/linux.py desktop --output "$(DIST)/desktop-$$(uname -m)"

release-linux-test: release-linux
	tests/release/linux.sh "$(DIST)/release"
	python3 packaging/release/linux.py all --input "$(TARGET_DIR)/release-stage" --revision 2 --output "$(TARGET_DIR)/release-upgrade"
	tests/release/containers.sh "$(DIST)/release" "$(TARGET_DIR)/release-upgrade"
