{
  mkNixpkgsBinary,
  mkSingleBinary,
  pkgsFor,
  linuxSystems,
  portableSystems,
  packageSetFor,
  staticSetFor,
  targetStrip,
  ...
} @ helpers: let
  system = "x86_64-linux";
  buildPkgs = pkgsFor system;

  fdVersion = "10.5.2";
  fdSources = {
    aarch64-darwin = {
      url = "https://github.com/sharkdp/fd/releases/download/v${fdVersion}/fd-v${fdVersion}-aarch64-apple-darwin.tar.gz";
      hash = "sha256-gb+YoW09cjDkqRI/zt4kPXHqMaV3ETR27UPxzfR3MWI=";
    };
    x86_64-linux = {
      url = "https://github.com/sharkdp/fd/releases/download/v${fdVersion}/fd-v${fdVersion}-x86_64-unknown-linux-musl.tar.gz";
      hash = "sha256-fi0H+iuIB2QqrsZ7filyqfvk2yb8s0CnNyOS20KyZpQ=";
    };
  };

  fdPackage = target: let
    source = fdSources.${target};
    archive = buildPkgs.fetchurl {
      inherit (source) url hash;
    };
  in
    buildPkgs.stdenvNoCC.mkDerivation {
      pname = "fd";
      version = fdVersion;
      inherit archive;
      dontUnpack = true;
      nativeBuildInputs = [buildPkgs.gnutar];
      installPhase = ''
        runHook preInstall
        tar -xzf "$archive" --strip-components=1
        install -Dm755 fd "$out/bin/fd"
        runHook postInstall
      '';
    };

  gixVersion = "0.62.0";
  gixSrc = buildPkgs.fetchFromGitHub {
    owner = "GitoxideLabs";
    repo = "gitoxide";
    rev = "541b4db0a59644b617a8b706b83af23e0b17f7f3";
    hash = "sha256-5r3hDf/MEN3DCmIRpudi7N6SluJ7CRZhuT9luqeMnQI=";
  };

  gixPackageFor = target: targetPkgs: let
    packageSet = packageSetFor target targetPkgs;
  in
    packageSet.gitoxide.overrideAttrs (old: {
      version = gixVersion;
      src = gixSrc;
      cargoHash = "sha256-RGpIsz7/1/VQ6Octf09pvEmryVRu8VMDsKAcaNiWebI=";
      meta =
        old.meta
        // {
          changelog = "https://github.com/GitoxideLabs/gitoxide/blob/${gixSrc.rev}/CHANGELOG.md";
        };
      buildInputs = [];
      prePatch =
        (old.prePatch or "")
        + packageSet.lib.optionalString (target == "x86_64-linux") ''
          # LLVM 21 lacks the VNNI intrinsic signatures used by this Rust toolchain.
          patch -d "$cargoDepsCopy/source-registry-0/adler32furious-0.1.1" -p1 \
            < ${../patches/gitoxide-adler32furious-llvm21.patch}
        '';
      preBuild =
        (old.preBuild or "")
        + ''
          # Override cargoUseSystemLibs after preConfigure to use prefixed vendored AWS-LC.
          export AWS_LC_SYS_USE_SYSTEM=0
        '';
      cargoBuildFlags = [
        "--bin"
        "gix"
        "--no-default-features"
        "--features"
        "max-pure"
      ];
      doCheck = false;
      doInstallCheck = false;
      installPhase = ''
        runHook preInstall
        install -Dm755 target/${packageSet.stdenv.hostPlatform.rust.rustcTarget}/release/gix "$out/bin/gix"
        runHook postInstall
      '';
      nativeInstallCheckInputs = [];
      preFixup = "";
      postFixup = "";
      postInstall = "";
    });

  gixDarwinArchiveName = "gitoxide-max-pure-v${gixVersion}-aarch64-apple-darwin";
  gixDarwinArchive = buildPkgs.fetchurl {
    url = "https://github.com/GitoxideLabs/gitoxide/releases/download/v${gixVersion}/${gixDarwinArchiveName}.tar.gz";
    hash = "sha256-51Ga2XzipyE5xIMGng7hqyPbNC973jT3VmmKArAIEGc=";
  };
  gixDarwinPackage = buildPkgs.stdenvNoCC.mkDerivation {
    pname = "gix";
    version = gixVersion;
    archive = gixDarwinArchive;
    dontUnpack = true;
    nativeBuildInputs = [buildPkgs.gnutar];
    installPhase = ''
      runHook preInstall
      tar -xzf "$archive" "${gixDarwinArchiveName}/gix" --strip-components=1
      install -Dm755 gix "$out/bin/gix"
      runHook postInstall
    '';
  };

  fdLinux = mkSingleBinary {
    name = "fd";
    synopsis = "Find filesystem entries by name and attributes";
    system = "x86_64-linux";
    package = fdPackage "x86_64-linux";
  };

  fdDarwin = mkSingleBinary {
    name = "fd";
    synopsis = "Find filesystem entries by name and attributes";
    system = "aarch64-darwin";
    package = fdPackage "aarch64-darwin";
  };
in {
  broot = import ./files/broot.nix helpers;
  spf = import ./files/superfile.nix helpers;

  fd =
    fdLinux
    // {
      targets = fdLinux.targets // fdDarwin.targets;
    };

  gix = let
    gixLinux = mkNixpkgsBinary {
      name = "gix";
      synopsis = "Inspect and manipulate Git repositories with a low-level Rust CLI";
      systems = linuxSystems;
      packageFor = gixPackageFor;
    };

    gixDarwin = mkSingleBinary {
      name = "gix";
      synopsis = "Inspect and manipulate Git repositories with a low-level Rust CLI";
      system = "aarch64-darwin";
      package = gixDarwinPackage;
    };
  in
    gixLinux
    // {
      targets = gixLinux.targets // gixDarwin.targets;
    };

  rc = mkNixpkgsBinary {
    name = "rc";
    aliases = ["rcedit"];
    synopsis = "Manage files in two panels and edit text with Rat Commander";
    systems = linuxSystems;
    packageFor = system: pkgs: let
      staticSet = staticSetFor system pkgs;
    in
      staticSet.rustPlatform.buildRustPackage (final: {
        pname = "rat-commander";
        version = "1.10.2";
        src = buildPkgs.fetchFromGitHub {
          owner = "dividebysandwich";
          repo = "rat-commander";
          tag = "v${final.version}";
          hash = "sha256-famkJfwd71a2L3+hzDVvoR0+vBYnRExlzz8Joa1nLxs=";
        };
        cargoHash = "sha256-aMqMbK/WGNJ1sjBcpwSCUCBf8TmAlE8O9iytXRrFRJM=";
        patches = [../patches/rat-commander-history.patch];
        buildNoDefaultFeatures = true;
        buildFeatures = ["sqlite"];
        dontCargoUseSystemLibs = true;
        env.RUSTFLAGS = "-C relocation-model=static";
        doCheck = system == "x86_64-linux";
        checkFlags = ["tests::rc" "tests::edit_flag" "tests::command_history" "tests::history_is_capped"];
        postInstall = ''
          ${targetStrip staticSet} -s "$out/bin/rc"
        '';
      });
  };

  rg = mkNixpkgsBinary {
    name = "rg";
    synopsis = "Search file contents with regular expressions";
    systems = portableSystems;
    packageFor = target: pkgs: let
      staticSet = staticSetFor target pkgs;
    in
      staticSet.ripgrep.overrideAttrs (final: old: {
        version = "16.0.0";
        src = buildPkgs.fetchFromGitHub {
          owner = "BurntSushi";
          repo = "ripgrep";
          tag = final.version;
          hash = "sha256-EW+k5vMcWYUdaTKpcyZcXj9DgIfsiesuJPrOD+5O/O8=";
        };
        cargoHash = "sha256-jq74hAlDGhkKHKkiLezAwnR0UDKc7Ydt3KYdMajagz4=";
        buildInputs =
          old.buildInputs
          ++ staticSet.lib.optional staticSet.stdenv.hostPlatform.isStatic staticSet.rust-jemalloc-sys;
      });
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = ["libiconv.2.dylib"];
  };

  fzf = mkNixpkgsBinary {
    name = "fzf";
    synopsis = "Filter and select items interactively with fuzzy matching";
    systems = portableSystems;
    packageFor = target: pkgs:
      (packageSetFor target pkgs).fzf.overrideAttrs (final: _: {
        version = "0.77.0";
        src = buildPkgs.fetchFromGitHub {
          owner = "junegunn";
          repo = "fzf";
          tag = "v${final.version}";
          hash = "sha256-lEOZcUXsUr4a4io7Eu0ejJXYT/sDcnCMhSMrx1UoMP0=";
        };
        vendorHash = "sha256-uzqrhBQRMzBdjuY+dWjVWkJDWqFSf57DhoU3W3amjCY=";
      });
  };
}
