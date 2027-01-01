{
  mkNixpkgsBinary,
  mkNixpkgsPackage,
  buildPkgs,
  axePortableCaBundle,
  linuxSystems,
  portableSystems,
  staticSetFor,
  packageSetFor,
  goDarwin,
  disableCdncheckIPv6Probe,
  ...
} @ helpers: let
  capshMinimal = packageSet:
    (packageSet.libcap.override {runtimeShell = "/bin/sh";}).overrideAttrs (old: {
      patches = (old.patches or []) ++ [../patches/capsh-use-axe-shell.patch];
    });
  opensslMinimal = packageSet:
    (packageSet.openssl.override {static = true;}).overrideAttrs (old: {
      outputs = ["out"];
      separateDebugInfo = false;
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--prefix=/usr"
          "--openssldir=/etc/ssl"
        ];
      installPhase = ''
        runHook preInstall
        install -Dm755 apps/openssl "$out/bin/openssl"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
      doCheck = false;
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });
  agePackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "age";
          subPackage = "./cmd/age";
        }
      else (packageSetFor target targetPkgs).age
    ).overrideAttrs
    (final: old: {
      version = "1.4.0";
      src = buildPkgs.fetchFromGitHub {
        owner = "FiloSottile";
        repo = "age";
        tag = "v${final.version}";
        hash = "sha256-nigbTdhVWlG9Hc6zuMg2Fdxub3AxMul9YIlV1yGhKtA=";
      };
      outputs = ["out"];
      subPackages = ["cmd/age"];
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          # TestScript builds helper commands without the package's ldflags.
          GO_EXTLINK_ENABLED = 0;
        };
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      preInstall = "";
    });

  gobusterPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "gobuster";
          subPackage = ".";
        }
      else (packageSetFor target targetPkgs).gobuster
    ).overrideAttrs
    (old: {
      patches = (old.patches or []) ++ [../patches/gobuster-bundled-roots.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} libgobuster/axe-ca-bundle.pem
        '';
    });

  interactshClientPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "interactsh";
          subPackage = "./cmd/interactsh-client";
          binary = "interactsh-client";
        }
      else (packageSetFor target targetPkgs).interactsh
    ).overrideAttrs
    (final: old: {
      pname = "interactsh-client";
      version = "1.4.1";
      src = buildPkgs.fetchFromGitHub {
        owner = "projectdiscovery";
        repo = "interactsh";
        tag = "v${final.version}";
        hash = "sha256-26EE10Cox/+Nof0+is4UzE7oaHCb3+9wiNWitAHjnCA=";
      };
      vendorHash = "sha256-QwsA04XqjZBrTKoiSI+AJWo0bS6L2WJoD93SMgpOpMU=";
      subPackages = ["cmd/interactsh-client"];
      patches = (old.patches or []) ++ [../patches/interactsh-client-disable-update-check.patch];
      postConfigure =
        (old.postConfigure or "")
        + ''
          asnmap=vendor/github.com/projectdiscovery/asnmap/libs
          chmod u+w "$asnmap" "$asnmap/client.go"
          substituteInPlace "$asnmap/client.go" \
            --replace-fail 'updateutils "github.com/projectdiscovery/utils/update"' "" \
            --replace-fail 'params.Decode(updateutils.GetpdtmParams(Version))' ""
        '';
    });

  nucleiTemplates = buildPkgs.nuclei-templates.overrideAttrs (final: old: {
    version = "10.5.5";
    src = buildPkgs.fetchFromGitHub {
      owner = "projectdiscovery";
      repo = "nuclei-templates";
      tag = "v${final.version}";
      hash = "sha256-71UCBcF6fifbdeIZeLAoy7/z0awpr05VI8RHG0UAIOw=";
    };
    installPhase =
      (old.installPhase or "")
      + ''
        install -m 444 .nuclei-ignore .new-additions templates-checksum.txt \
          "$out/share/nuclei-templates/"
      '';
  });
  nucleiBinaryFor = target: targetPkgs:
    disableCdncheckIPv6Probe (
      (
        if target == "aarch64-darwin"
        then
          goDarwin {
            package = "nuclei";
            subPackage = "./cmd/nuclei";
          }
        else (packageSetFor target targetPkgs).nuclei
      ).overrideAttrs
      (old: {
        patches = (old.patches or []) ++ [../patches/nuclei-axe-defaults.patch];
        postPatch =
          (old.postPatch or "")
          + ''
            substituteInPlace pkg/catalog/config/nucleiconfig.go \
              --replace-fail '@nucleiTemplatesVersion@' 'v${nucleiTemplates.version}'
          '';
      })
    );
  nucleiPackageFor = target: targetPkgs: let
    binary = nucleiBinaryFor target targetPkgs;
  in
    buildPkgs.runCommand "nuclei-${binary.version}-templates-${nucleiTemplates.version}"
    {
      inherit (binary) version;
      nativeBuildInputs = [buildPkgs.perl];
    }
    ''
      install -Dm755 ${binary}/bin/nuclei "$out/bin/nuclei"
      mkdir -p "$out/share"
      cp -a ${nucleiTemplates}/share/nuclei-templates "$out/share/"
      perl -0pi -e 's{/nix/store/}{/usr/local/}g' "$out/bin/nuclei"
      if grep -R -a -Fq /nix/store/ "$out"; then
        echo "nuclei: packaged tree contains a /nix/store reference" >&2
        exit 1
      fi
    '';
in {
  betterleaks = import ./security/betterleaks.nix helpers;
  katana = import ./security/katana.nix helpers;
  inherit (import ./security/yara.nix helpers) yara yarac;

  age = mkNixpkgsBinary {
    name = "age";
    synopsis = "Encrypt and decrypt files with explicit keys or passphrases";
    systems = portableSystems;
    packageFor = agePackageFor;
  };

  openssl = mkNixpkgsBinary {
    name = "openssl";
    synopsis = "Inspect certificates and perform cryptographic operations";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    packageFor = target: targetPkgs: opensslMinimal (staticSetFor target targetPkgs);
  };

  capsh = mkNixpkgsBinary {
    name = "capsh";
    synopsis = "Inspect and modify Linux capability state";
    systems = linuxSystems;
    packageFor = target: targetPkgs: capshMinimal (staticSetFor target targetPkgs);
  };

  getcap = mkNixpkgsBinary {
    name = "getcap";
    synopsis = "Print Linux file capabilities";
    systems = linuxSystems;
    packageFor = target: targetPkgs: capshMinimal (staticSetFor target targetPkgs);
  };

  getpcaps = mkNixpkgsBinary {
    name = "getpcaps";
    synopsis = "Print Linux process capabilities";
    systems = linuxSystems;
    packageFor = target: targetPkgs: capshMinimal (staticSetFor target targetPkgs);
  };

  setcap = mkNixpkgsBinary {
    name = "setcap";
    synopsis = "Set Linux file capabilities";
    systems = linuxSystems;
    packageFor = target: targetPkgs: capshMinimal (staticSetFor target targetPkgs);
  };

  ffuf = mkNixpkgsBinary {
    name = "ffuf";
    synopsis = "Fuzz web application paths and parameters";
    systems = portableSystems;
    packageFor = target: targetPkgs:
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "ffuf";
          subPackage = ".";
        }
      else (packageSetFor target targetPkgs).ffuf;
  };

  gobuster = mkNixpkgsBinary {
    name = "gobuster";
    synopsis = "Enumerate web paths, DNS names, and virtual hosts";
    systems = portableSystems;
    packageFor = gobusterPackageFor;
  };

  gori = mkNixpkgsBinary {
    name = "gori";
    synopsis = "Intercept HTTP traffic and test web applications from the terminal";
    systems = linuxSystems;
    packageFor = target: targetPkgs:
      buildPkgs.callPackage ./gori/default.nix {
        packageSet = packageSetFor target targetPkgs;
      };
  };

  interactsh-client = mkNixpkgsBinary {
    name = "interactsh-client";
    synopsis = "Generate out-of-band testing payloads and collect interactions";
    systems = portableSystems;
    packageFor = interactshClientPackageFor;
  };

  nuclei = mkNixpkgsPackage {
    name = "nuclei";
    synopsis = "Scan targets for known vulnerabilities using bundled templates";
    systems = portableSystems;
    packageFor = nucleiPackageFor;
    entrypoint = "bin/nuclei";
  };

  osv-scanner = mkNixpkgsBinary {
    name = "osv-scanner";
    synopsis = "Scan project dependencies and container images for known vulnerabilities";
    systems = portableSystems;
    packageFor = _: targetPkgs:
      buildPkgs.buildGo127Module (finalAttrs: {
        pname = "osv-scanner";
        version = "2.8.1";
        src = buildPkgs.fetchFromGitHub {
          owner = "google";
          repo = "osv-scanner";
          rev = "1ee9155198d8701459969e99cf07c9520a7f2111";
          hash = "sha256-Rm3ufuQx7u9kbXDuw0CYLGmpauGqyLtDhwvLnPAfTFE=";
        };
        vendorHash = "sha256-p0FY0uVFjLs77na3xBDxGM4J7lND/FLw6dc3DLfFLzA=";
        env.CGO_ENABLED = 0;
        ldflags = [
          "-s"
          "-w"
          "-linkmode=internal"
          "-X=github.com/google/osv-scanner/v2/internal/version.OSVVersion=${finalAttrs.version}"
          "-X=github.com/google/osv-scanner/v2/cmd/osv-scanner/internal/cmd.commit=${finalAttrs.src.rev}"
        ];
        # Keep every target on the Linux builder, including the Mach-O binary.
        postConfigure = ''
          export GOOS=${targetPkgs.go_1_27.GOOS} GOARCH=${targetPkgs.go_1_27.GOARCH}
          # The relative scan path is not a runtime dependency. Keep its
          # components separate so the Go string table cannot form /nix/store/.
          extractor=vendor/github.com/google/osv-scalibr/extractor/filesystem/os/nix/nix.go
          chmod u+w "$extractor"
          substituteInPlace "$extractor" \
            --replace-fail '!strings.HasPrefix(path, "nix/store/")' \
              'len(path) < 10 || path[:4] != "nix/" || path[4:10] != "store/"'
        '';
        buildPhase = ''
          runHook preBuild
          go build -buildmode=exe -p "$NIX_BUILD_CORES" -ldflags "''${ldflags[*]}" \
            -o "$TMPDIR/osv-scanner" ./cmd/osv-scanner
          runHook postBuild
        '';
        installPhase = ''
          runHook preInstall
          install -Dm755 "$TMPDIR/osv-scanner" "$out/bin/osv-scanner"
          runHook postInstall
        '';
        dontStrip = true;
        doCheck = false;
      });
  };
}
