# shellcheck shell=sh
# Some build images have no Rust. Cloudflare Pages' is one of them, and since Pages is
# what publishes this site, that is not an image this repository may assume away.
#
# Source this file, do not run it: everything it does is put cargo on PATH, and a PATH
# set in a child process is gone the moment the child is.
#
# Nothing is installed when cargo is already there, so on a developer's machine and on
# the Actions image this file costs one `command -v`.

# An image with rustup installed and its shims off PATH counts as having Rust.
PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export PATH

if ! command -v cargo >/dev/null 2>&1; then
    # Under target/, which is gitignored, so a build that bootstrapped its own compiler
    # leaves nothing untracked behind.
    CARGO_HOME="$PWD/target/rust-bootstrap/cargo"
    RUSTUP_HOME="$PWD/target/rust-bootstrap/rustup"
    PATH="$CARGO_HOME/bin:$PATH"
    export CARGO_HOME RUSTUP_HOME PATH

    if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
        installer=$(mktemp)
        curl --proto '=https' --tlsv1.2 -fsSL --retry 3 https://sh.rustup.rs -o "$installer"
        # `none`: the toolchain is named by rust-toolchain.toml, and the rustup shim
        # installs that - stable, and the wasm32 target it asks for - on the first cargo
        # command. Installing a default here would download one toolchain to throw it
        # away for another.
        sh "$installer" -y --no-modify-path --profile minimal --default-toolchain none
        rm -f "$installer"
    fi
fi
