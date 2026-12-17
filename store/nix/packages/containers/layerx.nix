{
  mkNixpkgsBinary,
  buildPkgs,
  portableSystems,
  packageSetFor,
  ...
}: let
  version = "1.7.0";
  commit = "5a5207bf3db1dc47c367d0713927e3144e9515a5";
  src = buildPkgs.fetchFromGitHub {
    owner = "deveshctl";
    repo = "layerx";
    tag = "v${version}";
    hash = "sha256-owhyETgubSQbEhmjCJJY05s4Jz4qaISN7qvNvJw6Re4=";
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
      vendorHash = "sha256-xyEz8IeD5yU5BqEceGbzLCIRWOHTRiniwUVOak5y2iA=";
      subPackages = ["."];
      env.CGO_ENABLED = 0;
      ldflags = [
        "-s"
        "-w"
        "-linkmode=internal"
        "-X main.version=${version}"
        "-X main.commit=${commit}"
        "-X main.date=2026-12-15T03:49:34Z"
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
