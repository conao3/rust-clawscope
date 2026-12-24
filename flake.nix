{
  description = "clawscope - CLI tool to inspect OpenClaw agent sessions";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{ flake-parts, rust-overlay, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      imports = [ inputs.treefmt-nix.flakeModule ];

      systems = [
        "x86_64-linux"
        "aarch64-darwin"
      ];

      perSystem =
        {
          config,
          pkgs,
          system,
          ...
        }:
        let
          cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
          rustToolchain = pkgs.rust-bin.stable.latest.default.override {
            extensions = [
              "rust-src"
              "rust-analyzer"
            ];
          };
          leanfran = pkgs.stdenv.mkDerivation (finalAttrs: {
            pname = "leanfran";
            version = cargoToml.dependencies.leanfran.version;
            src = pkgs.fetchFromGitHub {
              owner = "conao3";
              repo = "lean-leanfran";
              tag = "v${finalAttrs.version}";
              hash = "sha256-jgM/VXf89mbqIbVv2n2QGuMpSPNjpnfUXqhfwCHgOk4=";
            };
            nativeBuildInputs = [
              pkgs.lean4
              pkgs.makeWrapper
            ];
            buildPhase = ''
              runHook preBuild
              lake build leanfran
              runHook postBuild
            '';
            installPhase = ''
              runHook preInstall
              install -Dm755 .lake/build/bin/leanfran $out/bin/leanfran
              wrapProgram $out/bin/leanfran --set-default LEAN_SYSROOT ${pkgs.lean4}
              runHook postInstall
            '';
            meta.mainProgram = "leanfran";
          });
        in
        {
          _module.args.pkgs = import inputs.nixpkgs {
            inherit system;
            overlays = [ (import rust-overlay) ];
          };

          treefmt = {
            projectRootFile = "flake.nix";
            programs.nixfmt.enable = true;
            programs.rustfmt = {
              enable = true;
              package = rustToolchain;
            };
            settings.global.excludes = [ "src/generated/*" ];
          };

          devShells.default = pkgs.mkShell {
            buildInputs = [
              rustToolchain
              leanfran
              pkgs.git
              pkgs.lean4
            ];

            shellHook = ''
              echo >&2 "clawscope dev shell"
              echo >&2 "  make check    - format check, Lean proofs, clippy, test, build, package"
              echo >&2 "  make generate - regenerate src/generated from lean/"
              echo >&2 "  cargo test    - run tests"
              echo >&2 "  cargo run -- session list-sessions --output text  - list sessions"
            '';
          };

          packages.default = pkgs.rustPlatform.buildRustPackage {
            pname = cargoToml.package.name;
            version = cargoToml.package.version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            meta = {
              description = cargoToml.package.description;
              homepage = cargoToml.package.repository;
              license = pkgs.lib.licenses.asl20;
              mainProgram = "clawscope";
            };
          };

          checks.default = config.packages.default;
        };
    };
}
