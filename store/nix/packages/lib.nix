{
  nixpkgs,
  additionalCaBundle ? null,
}: let
  lib = nixpkgs.lib;
  # Apply security updates to the libraries and compilers used by Store
  # payloads, not just the standalone CLI packages.
  storeUpdates = _: prev: let
    forPayload = prev.stdenv.hostPlatform.isStatic || prev.stdenv.hostPlatform.isDarwin;
  in {
    go_1_27 = prev.go_1_27.overrideAttrs (final: _: {
      version = "1.27.5";
      src = buildPkgs.fetchurl {
        url = "https://go.dev/dl/go${final.version}.src.tar.gz";
        hash = "sha256-cri6xmlmaxpycG8HA7q/iTbzFhg6/UzcR5rbKlmzR3k=";
      };
    });
    openssl_3_5 =
      if !forPayload
      then prev.openssl_3_5
      else
        prev.openssl_3_5.overrideAttrs (final: _: {
          version = "3.5.10";
          src = buildPkgs.fetchurl {
            url = "https://github.com/openssl/openssl/releases/download/openssl-${final.version}/openssl-${final.version}.tar.gz";
            hash = "sha256-gJxzAi372l3HxsaQjLg41Zy7rOYcAvTmtcvws8RWygM=";
          };
        });
    curlMinimal =
      if !forPayload
      then prev.curlMinimal
      else
        prev.curlMinimal.overrideAttrs (final: _: {
          version = "8.24.0";
          src = buildPkgs.fetchurl {
            url = "https://curl.se/download/curl-${final.version}.tar.xz";
            hash = "sha256-/CGGgXo5ZsyZVn2l1yhLzV7QU41lSmNPZm6+7uvksXQ=";
          };
        });
  };
  pkgsFor = system:
    import nixpkgs {
      inherit system;
      overlays = [storeUpdates];
    };

  buildPkgs = pkgsFor "x86_64-linux";
  axeOpenSslCaBundle = buildPkgs.runCommand "axe-openssl-ca-bundle.pem" {} ''
    cat ${buildPkgs.cacert}/etc/ssl/certs/ca-bundle.crt > "$out"
    ${lib.optionalString (additionalCaBundle != null) ''
      printf '\n' >> "$out"
      cat ${additionalCaBundle} >> "$out"
    ''}
  '';
  axePortableCaBundle = buildPkgs.runCommand "axe-portable-ca-bundle.pem" {} ''
    cat ${buildPkgs.cacert}/etc/ssl/certs/ca-no-trust-rules-bundle.crt > "$out"
    ${lib.optionalString (additionalCaBundle != null) ''
      printf '\n' >> "$out"
      cat ${additionalCaBundle} >> "$out"
    ''}
  '';

  linuxSystems = [
    "aarch64-linux"
    "x86_64-linux"
  ];
  darwinSystems = ["aarch64-darwin"];
  portableSystems = darwinSystems ++ linuxSystems;

  # aarch64-linux lacks native static package sets; use the cross musl set.
  staticSetFor = target: targetPkgs:
    if target == "aarch64-linux"
    then buildPkgs.pkgsCross.aarch64-multiplatform-musl.pkgsStatic
    else targetPkgs.pkgsStatic;

  # The complete Darwin static set is not consistently evaluable. Packages
  # that need static third-party libraries opt into staticSetFor directly.
  # Everything else uses the regular package set and macOS system libraries.
  packageSetFor = target: targetPkgs:
    if target == "aarch64-darwin"
    then targetPkgs
    else staticSetFor target targetPkgs;

  targetStrip = packageSet: "${packageSet.stdenv.cc.targetPrefix}strip";

  portableTerminals = [
    "alacritty"
    "ansi"
    "contour"
    "foot"
    "foot-direct"
    "kitty"
    "linux"
    "rxvt"
    "rxvt-256color"
    "screen"
    "screen-256color"
    "screen.xterm-256color"
    "st"
    "st-256color"
    "tmux"
    "tmux-256color"
    "tmux-direct"
    "vt100"
    "vt220"
    "vte"
    "vte-256color"
    "wezterm"
    "xterm"
    "xterm-256color"
    "xterm-ghostty"
    "xterm-kitty"
    "xterm-direct"
  ];

  ghosttyTerminfo =
    buildPkgs.runCommand "ghostty-terminfo-${buildPkgs.ghostty.version}" {
      nativeBuildInputs = [buildPkgs.zig_0_15];
      passAsFile = ["generator"];
      generator = ''
        const std = @import("std");
        const ghostty = @import("ghostty.zig").ghostty;

        pub fn main() !void {
            var buffer: [1024]u8 = undefined;
            var writer = std.fs.File.stdout().writer(&buffer);
            try ghostty.encode(&writer.interface);
            try writer.end();
        }
      '';
    } ''
      cp ${buildPkgs.ghostty.src}/src/terminfo/{ghostty.zig,Source.zig} .
      cp "$generatorPath" main.zig
      zig run main.zig -O ReleaseSafe \
        --cache-dir "$TMPDIR/zig-cache" \
        --global-cache-dir "$TMPDIR/zig-global-cache" > "$out"
    '';

  # Static ncurses with compiled-in descriptions of common terminals, for
  # hosts without a usable terminfo database.
  portableNcurses = packageSet:
    (packageSet.ncurses.override {
      enableStatic = true;
      withCxx = false;
    }).overrideAttrs (old: {
      nativeBuildInputs = (old.nativeBuildInputs or []) ++ [buildPkgs.ncurses];
      postPatch =
        (old.postPatch or "")
        + ''
          substituteInPlace ncurses/tinfo/MKfallback.sh \
            --replace-fail '"$tic_path" -o $tmp_info -x "$terminfo_src" >&2' \
              '"$tic_path" -o $tmp_info -x "$terminfo_src" >&2
          "$tic_path" -o $tmp_info -x "${buildPkgs.kitty.src}/terminfo/kitty.terminfo" >&2 || exit 1
          "$tic_path" -o $tmp_info -x "${ghosttyTerminfo}" >&2 || exit 1'
        '';
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--with-fallbacks=${lib.concatStringsSep "," portableTerminals}"
          "--with-tic-path=${buildPkgs.ncurses}/bin/tic"
          "--with-infocmp-path=${buildPkgs.ncurses}/bin/infocmp"
          "--with-default-terminfo-dir=/usr/share/terminfo"
          "--disable-db-install"
          "--without-tests"
        ];
    });

  # Build pure-Go Darwin binaries on the Linux builder. Starting from the
  # Linux package keeps the derivation's build system x86_64-linux; changing
  # GOOS/GOARCH on a native Darwin derivation would still require a Mac.
  goDarwin = {
    package,
    subPackage,
    binary ? package,
    buildGoModule ? null,
  }:
    (
      if buildGoModule == null
      then buildPkgs.${package}
      else buildPkgs.${package}.override {inherit buildGoModule;}
    ).overrideAttrs (old: {
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          GOOS = "darwin";
          GOARCH = "arm64";
        };
      outputs = ["out"];
      buildPhase = ''
        runHook preBuild
        export GOCACHE="$TMPDIR/go-cache"
        export GOTOOLCHAIN=local
        # A same-named source directory makes go build -o write inside it.
        go build -buildmode=exe -trimpath \
          -ldflags "-linkmode internal ${toString (old.ldflags or [])}" \
          -o "$TMPDIR/${binary}" ${subPackage}
        runHook postBuild
      '';
      installPhase = ''
        runHook preInstall
        install -Dm755 "$TMPDIR/${binary}" "$out/bin/${binary}"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
      dontStrip = true;
      doCheck = false;
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });

  disableCdncheckIPv6Probe = package:
    package.overrideAttrs (old: {
      postConfigure =
        (old.postConfigure or "")
        + ''
          if [[ ! -d vendor/github.com/projectdiscovery/cdncheck && "''${GOPROXY:-}" == file://* ]]; then
            go mod vendor
            export GOFLAGS="$GOFLAGS -mod=vendor"
          fi
          if [[ -d vendor/github.com/projectdiscovery/cdncheck ]]; then
            chmod -R u+w vendor/github.com/projectdiscovery/cdncheck
            patch -d vendor/github.com/projectdiscovery/cdncheck -p1 \
              < ${../patches/cdncheck-disable-ipv6-probe.patch}
          fi
        '';
    });

  mkSingleBinary = {
    name,
    synopsis,
    system,
    package,
    aliases ? [],
  }: {
    inherit name aliases synopsis;
    channels.stable = package.version;
    artifact = {
      type = "single_binary";
      path = "bin/${name}";
    };
    targets.${system} = package;
  };

  mkNixpkgsBinary = {
    name,
    synopsis,
    systems,
    packageFor,
    aliases ? [],
    rewriteBuildConfigurationPaths ? false,
    darwinSystemLibraries ? [],
  }: let
    targetPackages = lib.genAttrs systems (
      system: let
        targetPkgs = pkgsFor system;
        package = packageFor system targetPkgs;
        executable = targetPkgs.lib.getExe' package name;
      in
        buildPkgs.runCommand "${name}-${package.version}"
        {
          inherit (package) version;
          nativeBuildInputs = [buildPkgs.perl];
        }
        ''
          install -Dm755 ${executable} "$out/bin/${name}"
          perl -0pi -e 's{(/nix/store/[0-9a-z]{32}-[^/\x00]+)/(etc/(?:mime\.types|protocols|services))}{"/" x (length($1) + 1) . $2}ge' "$out/bin/${name}"
          perl -0pi -e 's{(/nix/store/[0-9a-z]{32}-[^/\x00]+)/share/zoneinfo}{"/" x (length($1) - 3) . "usr/share/zoneinfo"}ge' "$out/bin/${name}"
          # Keep Mach-O offsets stable while remapping SDK-backed libraries to macOS.
          ${lib.optionalString (system == "aarch64-darwin") (
            lib.concatMapStringsSep "\n" (library: ''
              perl -0pi -e 's{(/nix/store/[0-9a-z]{32}-[^/\x00]+/lib/\Q${library}\E)(?=\x00)}{my $replacement = "/usr/lib/${library}"; $replacement . "\x00" x (length($1) - length($replacement))}ge' "$out/bin/${name}"
            '')
            darwinSystemLibraries
          )}
          ${lib.optionalString rewriteBuildConfigurationPaths ''
            # Some tools expose Nix configure arguments only as diagnostic text.
            # Keep the binary size stable while making that text host-independent.
            perl -0pi -e 's{/nix/store/}{/usr/local/}g' "$out/bin/${name}"
          ''}
          if grep -aFq /nix/store/ "$out/bin/${name}"; then
            echo "${name}: packaged binary still references /nix/store" >&2
            exit 1
          fi
        ''
    );
    versions = lib.unique (map (system: targetPackages.${system}.version) systems);
  in
    assert lib.assertMsg (systems != []) "Nixpkgs binary ${name} must have at least one target";
    assert lib.assertMsg (
      builtins.length versions == 1
    ) "Nixpkgs binary ${name} must have one version across all targets"; {
      inherit name aliases synopsis;
      channels.stable = builtins.head versions;
      artifact = {
        type = "single_binary";
        path = "bin/${name}";
      };
      targets = targetPackages;
    };

  mkUpstreamPackage = {
    name,
    version,
    system,
    url,
    hash,
    buildSystem ? system,
  }: let
    pkgs = pkgsFor buildSystem;
  in
    pkgs.stdenvNoCC.mkDerivation {
      pname = name;
      inherit version;

      src = pkgs.fetchurl {
        inherit url hash;
      };

      dontUnpack = true;
      installPhase = ''
        runHook preInstall
        install -Dm755 "$src" "$out/bin/${name}"
        runHook postInstall
      '';
    };

  mkUpstreamBinary = {
    name,
    version,
    synopsis,
    system,
    url,
    hash,
    aliases ? [],
  }:
    mkSingleBinary {
      inherit
        name
        synopsis
        system
        aliases
        ;
      package = mkUpstreamPackage {
        inherit
          name
          version
          system
          url
          hash
          ;
      };
    };

  mkUpstreamBinaries = {
    name,
    version,
    synopsis,
    sources,
    aliases ? [],
  }: {
    inherit
      name
      aliases
      synopsis
      ;
    channels.stable = version;
    artifact = {
      type = "single_binary";
      path = "bin/${name}";
    };
    targets =
      lib.mapAttrs (
        system: source:
          mkUpstreamPackage (
            {
              inherit name version system;
            }
            // source
          )
      )
      sources;
  };

  mkNixpkgsPackage = {
    name,
    synopsis,
    systems,
    packageFor,
    entrypoint,
    aliases ? [],
  }: let
    targetPackages = lib.genAttrs systems (system: packageFor system (pkgsFor system));
    versions = lib.unique (map (system: targetPackages.${system}.version) systems);
  in
    assert lib.assertMsg (systems != []) "Nixpkgs package ${name} must have at least one target";
    assert lib.assertMsg (
      builtins.length versions == 1
    ) "Nixpkgs package ${name} must have one version across all targets"; {
      inherit name aliases synopsis;
      channels.stable = builtins.head versions;
      artifact = {
        type = "package";
        inherit entrypoint;
      };
      targets = targetPackages;
    };

  mkPackageSet = categories: let
    categoryDefinitions = lib.concatLists (
      lib.mapAttrsToList (
        category: packages:
          lib.mapAttrsToList (attribute: definition: {
            inherit attribute;
            value =
              definition
              // {
                id = "${category}/${definition.name}";
              };
          })
          packages
      )
      categories
    );
    attributes = map ({attribute, ...}: attribute) categoryDefinitions;
    definitions = assert lib.assertMsg (
      builtins.length attributes == builtins.length (lib.unique attributes)
    ) "AXE Store package attributes must be globally unique";
      builtins.listToAttrs (
        map ({
          attribute,
          value,
        }:
          lib.nameValuePair attribute value)
        categoryDefinitions
      );
    systems = lib.unique (
      lib.concatMap (definition: builtins.attrNames definition.targets) (builtins.attrValues definitions)
    );
  in {
    metadata =
      lib.mapAttrs (
        _: definition:
          (removeAttrs definition ["targets"]) // {targets = builtins.attrNames definition.targets;}
      )
      definitions;

    packages = lib.genAttrs systems (
      system:
        lib.mapAttrs (_: definition: definition.targets.${system}) (
          lib.filterAttrs (_: definition: builtins.hasAttr system definition.targets) definitions
        )
    );
  };
in {
  inherit
    buildPkgs
    axeOpenSslCaBundle
    axePortableCaBundle
    linuxSystems
    darwinSystems
    portableSystems
    staticSetFor
    packageSetFor
    targetStrip
    portableNcurses
    goDarwin
    disableCdncheckIPv6Probe
    mkPackageSet
    mkSingleBinary
    mkNixpkgsBinary
    mkNixpkgsPackage
    mkUpstreamBinary
    mkUpstreamBinaries
    pkgsFor
    ;
}
