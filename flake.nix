{
  description = "clawscope - CLI tool to inspect OpenClaw agent sessions";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachSystem [ "x86_64-linux" "aarch64-darwin" ] (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };
        rustToolchain = pkgs.rust-bin.stable.latest.default;
      in
      {
        devShells.default = pkgs.mkShell {
          buildInputs = [
            rustToolchain
            pkgs.pkg-config
            pkgs.git
          ];

          shellHook = ''
            echo >&2 "clawscope dev shell"
            echo >&2 "  cargo build   - build the project"
            echo >&2 "  cargo test    - run tests"
            echo >&2 "  cargo run -- session list-sessions --output text  - list sessions"
          '';
        };

        packages.default = pkgs.rustPlatform.buildRustPackage {
          pname = "clawscope";
          version = "0.2.1";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
        };
      }
    );
}
