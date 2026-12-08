{
  mkNixpkgsBinary,
  buildPkgs,
  portableSystems,
  packageSetFor,
  ...
}: let
  version = "1.6.4";
  commit = "80b8073f0ec41a1dc24332301896931d4bf2f460";
  src = buildPkgs.fetchFromGitHub {
    owner = "deveshctl";
    repo = "layerx";
    tag = "v${version}";
    hash = "sha256-JHp6LAE/e63jHPxuSSi2qdrXyLuQEr+8BQq+O0Fi1To=";
  };

  packageFor = system: pkgs: let
    isDarwin = system == "aarch64-darwin";
    packageSet =
      if isDarwin
      then buildPkgs
      else packageSetFor system pkgs;
    package = packageSet.buildGo127Module {
      pname = "layerx";
      inherit version src;
      vendorHash = "sha256-j79xFXZ5TsjaTs8WJfmiWDf3tIX0mrxLOmkZjl7NewM=";
      subPackages = ["."];
      env.CGO_ENABLED = 0;
      ldflags = [
        "-s"
        "-w"
        "-linkmode=internal"
        "-X main.version=${version}"
        "-X main.commit=${commit}"
        "-X main.date=2026-10-19T10:05:39Z"
      ];
      doCheck = system == "x86_64-linux";
      checkPhase = ''
        runHook preCheck
        export GOFLAGS="''${GOFLAGS//-trimpath/}"
        go test ./...
        runHook postCheck
      '';
      meta = {
        description = "Terminal container image layer inspector";
        homepage = "https://github.com/deveshctl/layerx";
        license = buildPkgs.lib.licenses.mit;
        mainProgram = "layerx";
        platforms = portableSystems;
      };
    };
  in
    if isDarwin
    then
      package.overrideAttrs (old: {
        env =
          old.env
          // {
            GOOS = "darwin";
            GOARCH = "arm64";
          };
        buildPhase = ''
          runHook preBuild
          go build -buildmode=exe -trimpath \
            -ldflags "${toString old.ldflags}" \
            -o "$TMPDIR/layerx" .
          runHook postBuild
        '';
        installPhase = ''
          runHook preInstall
          install -Dm755 "$TMPDIR/layerx" "$out/bin/layerx"
          runHook postInstall
        '';
        dontStrip = true;
      })
    else package;
in
  mkNixpkgsBinary {
    name = "layerx";
    synopsis = "Inspect container image layers in a terminal UI or CI";
    systems = portableSystems;
    inherit packageFor;
  }
