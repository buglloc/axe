{
  mkNixpkgsBinary,
  buildPkgs,
  packageSetFor,
  linuxSystems,
  ...
}: let
  superfilePackageFor = target: targetPkgs:
    (packageSetFor target targetPkgs).superfile.overrideAttrs (final: old: {
      version = "1.6.1";
      src = buildPkgs.fetchFromGitHub {
        owner = "yorukot";
        repo = "superfile";
        tag = "v${final.version}";
        hash = "sha256-YZXCowWe0R9LiNcBPWZiznnLWyPnjBnROsE2wUjJowY=";
      };
      vendorHash = "sha256-L4lA3TnsPpFxcEw+lzJE6WkFSBzUCrw7WTNAZNB7OGU=";
      outputs = ["out"];
      subPackages = ["."];
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          GO_EXTLINK_ENABLED = 0;
        };
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      postConfigure =
        (old.postConfigure or "")
        + ''
          # Keep the pinned vendor hash while changing startup and config loading.
          patch -p1 < ${../../patches/superfile-portable-defaults.patch}
        '';
      postInstall = ''
        mv "$out/bin/superfile" "$out/bin/spf"
      '';
      doCheck = target == "x86_64-linux";
      checkPhase = ''
        runHook preCheck
        export GOFLAGS=''${GOFLAGS//-trimpath/}
        go test ./src/pkg/utils ./src/internal/common ./src/internal/ui/sidebar ./src/pkg/file_preview
        runHook postCheck
      '';
      doInstallCheck = false;
      meta = (old.meta or {}) // {mainProgram = "spf";};
    });
in
  mkNixpkgsBinary {
    name = "spf";
    synopsis = "Browse and manage files in a terminal interface with built-in previews";
    systems = linuxSystems;
    packageFor = superfilePackageFor;
  }
