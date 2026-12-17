{
  mkNixpkgsBinary,
  buildPkgs,
  packageSetFor,
  portableSystems,
  goDarwin,
  axePortableCaBundle,
  ...
}: let
  version = "2.0.3";
  src = buildPkgs.fetchFromGitHub {
    owner = "betterleaks";
    repo = "betterleaks";
    rev = "bc75d2b1c15aa90276023ec7fd4c61ef5853af76";
    hash = "sha256-1Y9xWnatnJkayvBwbI9VZcqu8JSJ7GUFty5rz314jYo=";
  };
  betterleaksPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "betterleaks";
          subPackage = ".";
        }
      else (packageSetFor target targetPkgs).betterleaks
    ).overrideAttrs (old:
      {
        inherit version src;
        vendorHash = "sha256-lpno7O9u27gSlCNjkEmPTXsqDKI8Q0/XdFmI0JAk/Ss=";
        outputs = ["out"];
        patches = (old.patches or []) ++ [../../patches/betterleaks-embedded-ca.patch];
        postPatch =
          (old.postPatch or "")
          + ''
            cp ${axePortableCaBundle} cmd/axe-ca-bundle.pem
          '';
        env =
          (old.env or {})
          // {
            CGO_ENABLED = 0;
            GOFLAGS = "${old.env.GOFLAGS or ""} -buildmode=exe";
          };
        ldflags = [
          "-s"
          "-w"
          "-linkmode=internal"
          "-X=github.com/betterleaks/betterleaks/v2/version.Version=${version}"
        ];
        nativeCheckInputs = (old.nativeCheckInputs or []) ++ [buildPkgs.git];
        postInstall = "";
        meta =
          (old.meta or {})
          // {
            changelog = "https://github.com/betterleaks/betterleaks/releases/tag/v${version}";
          };
      }
      // buildPkgs.lib.optionalAttrs (target == "aarch64-darwin") {
        # goDarwin captures nixpkgs ldflags before the release version override.
        buildPhase = ''
          runHook preBuild
          export GOCACHE="$TMPDIR/go-cache"
          export GOTOOLCHAIN=local
          go build -buildmode=exe -trimpath \
            -ldflags "''${ldflags[*]}" \
            -o "$TMPDIR/betterleaks" .
          runHook postBuild
        '';
      });
in
  mkNixpkgsBinary {
    name = "betterleaks";
    synopsis = "Scan files, stdin, and Git history for secrets with optional validation";
    systems = portableSystems;
    packageFor = betterleaksPackageFor;
  }
