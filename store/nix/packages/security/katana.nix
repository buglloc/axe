{
  mkNixpkgsBinary,
  axePortableCaBundle,
  packageSetFor,
  portableSystems,
  goDarwin,
  buildPkgs,
  buildGo1274Module,
  ...
}: let
  version = "1.9.0";
  patchKatana = package:
    package.overrideAttrs (old: {
      inherit version;
      src = buildPkgs.fetchFromGitHub {
        owner = "projectdiscovery";
        repo = "katana";
        tag = "v${version}";
        hash = "sha256-WRMzoJoOx8q9QSKOwNBu202+iumc2i6SFFxfMlynA6g=";
      };
      vendorHash = "sha256-XN2/NB39I/c3XVNWflXjc3Klwh/ZcuxsXVow4wmVwkg=";
      outputs = ["out"];
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          GOFLAGS = "${old.env.GOFLAGS or ""} -buildmode=exe";
        };
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      postConfigure =
        (old.postConfigure or "")
        + ''
          # Keep the upstream vendor hash when removing downloader imports.
          patch -p1 < ${../../patches/katana-axe-defaults.patch}
          patch -p1 < ${../../patches/katana-embedded-ca.patch}
          cp ${axePortableCaBundle} cmd/katana/axe-ca-bundle.pem
        '';
    });
  katanaDarwin = patchKatana (goDarwin {
    package = "katana";
    subPackage = "./cmd/katana";
    buildGoModule = buildGo1274Module buildPkgs;
  });
  katanaPackageFor = target: targetPkgs:
    if target == "aarch64-darwin"
    then katanaDarwin
    else let
      packageSet = packageSetFor target targetPkgs;
    in
      (patchKatana (packageSet.katana.override {buildGoModule = buildGo1274Module packageSet;})).overrideAttrs (_: {
        # The same vendor tree serves all platforms; download it once.
        inherit (katanaDarwin) goModules;
      });
in
  mkNixpkgsBinary {
    name = "katana";
    synopsis = "Crawl web applications and discover URLs and endpoints";
    systems = portableSystems;
    packageFor = katanaPackageFor;
  }
