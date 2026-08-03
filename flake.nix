{
  description = "Promptus secure prompt UI protocol and GPUI renderer proof of concept";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs { inherit system; }));
    in {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo rustc rustfmt clippy pkg-config clang cmake perl git
            wayland wayland-protocols libxkbcommon libGL vulkan-loader mesa
            fontconfig freetype expat openssl
            libx11 libxcursor libxi libxinerama libxrandr libxcb
            sway grim jq imagemagick
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            wayland libxkbcommon libGL vulkan-loader mesa fontconfig freetype expat
            libx11 libxcursor libxi libxinerama libxrandr libxcb
          ]);
          RUST_BACKTRACE = "1";
        };
      });

      apps = forAllSystems (pkgs: {
        promptus-cli = {
          type = "app";
          program = toString (pkgs.writeShellScript "promptus-cli" ''
            set -eu
            if [ ! -f "$PWD/Cargo.toml" ] || [ ! -d "$PWD/crates/promptus-cli" ]; then
              echo "run this command from the Promptus repository root" >&2
              exit 1
            fi
            exec ${pkgs.nix}/bin/nix develop "$PWD" --command cargo run -q -p promptus-cli -- "$@"
          '');
        };

        screenshots = {
          type = "app";
          program = toString (pkgs.writeShellScript "promptus-screenshots" ''
            set -eu
            if [ ! -f "$PWD/flake.nix" ] || [ ! -x "$PWD/scripts/generate-screenshots.sh" ]; then
              echo "run this command from the Promptus repository root" >&2
              exit 1
            fi
            exec ${pkgs.nix}/bin/nix develop "$PWD" --command "$PWD/scripts/generate-screenshots.sh"
          '');
        };
      });
    };
}
