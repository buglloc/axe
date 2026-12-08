{
  lib,
  stdenvNoCC,
  fetchurl,
  fetchFromGitHub,
  fetchgit,
  linkFarm,
  pkg-config,
  packageSet,
}: let
  # Gori requires Crystal >= 1.22; the pinned nixpkgs compiler is 1.19.
  crystal = stdenvNoCC.mkDerivation rec {
    pname = "gori-crystal";
    version = "1.22.3";
    src = fetchurl {
      url = "https://github.com/crystal-lang/crystal/releases/download/${version}/crystal-${version}-1-linux-x86_64-bundled.tar.gz";
      hash = "sha256-FAMC7LYxa2ICiVyvOkdkgQoNYLDKLYHIFWiRFx3C/2A=";
    };
    dontStrip = true;
    installPhase = ''
      runHook preInstall
      install -Dm755 bin/crystal "$out/bin/crystal"
      mkdir -p "$out/share/crystal"
      cp -R share/crystal/src "$out/share/crystal/"
      runHook postInstall
    '';
  };
  shards = linkFarm "gori-shards" (
    lib.mapAttrsToList (name: source: {
      inherit name;
      path = fetchgit source;
    }) (import ../../assets/gori-shards.nix)
  );
  opensslPortable = packageSet.openssl.overrideAttrs (old: {
    configureFlags =
      (old.configureFlags or [])
      ++ [
        "--prefix=/usr"
        "--openssldir=/etc/ssl"
        "--libdir=lib"
      ];
    outputs = ["out"];
    installPhase = ''
      runHook preInstall
      staged="$(mktemp -d)"
      make install_sw DESTDIR="$staged"
      mkdir -p "$out"
      cp -R "$staged/usr/lib" "$staged/usr/include" "$out/"
      substituteInPlace "$out"/lib/pkgconfig/*.pc \
        --replace-fail 'prefix=/usr' "prefix=$out"
      rm -rf "$staged"
      runHook postInstall
    '';
    postInstall = "";
    postFixup = "";
  });
  libraries = with packageSet; [
    boehmgc
    brotli
    gmp
    libevent
    libyaml
    opensslPortable
    pcre2
    sqlite
    zlib
    zstd
  ];
in
  packageSet.stdenv.mkDerivation {
    pname = "gori";
    version = "0.10.0";
    src = fetchFromGitHub {
      owner = "hahwul";
      repo = "gori";
      rev = "f6326562df3699b7b3d90323bb045d3106b3c052";
      hash = "sha256-jvARW0xpqhy78leYnMB6kfuu8PoDPgr8Yhd6/xk9Ijk=";
    };
    patches = [
      ../../patches/gori-disable-automatic-update-check.patch
      ../../patches/gori-portable-nix-detection.patch
    ];
    strictDeps = true;
    nativeBuildInputs = [crystal pkg-config];
    buildInputs = libraries;
    env = {
      CRYSTAL_PATH = "lib:crystal-stdlib";
      CRYSTAL_LIBRARY_PATH = lib.makeLibraryPath libraries;
      CC = "${packageSet.stdenv.cc}/bin/${packageSet.stdenv.cc.targetPrefix}cc";
    };
    configurePhase = ''
      runHook preConfigure
      mkdir lib
      cp -RL ${shards}/. lib/
      chmod -R u+w lib
      cp -R ${crystal}/share/crystal/src crystal-stdlib
      export CRYSTAL_CACHE_DIR="$TMPDIR/crystal-cache"
      runHook postConfigure
    '';
    buildPhase = ''
      runHook preBuild
      crystal build src/main.cr -o gori --release --no-debug --static \
        --target ${packageSet.stdenv.hostPlatform.config} --threads "$NIX_BUILD_CORES"
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      install -Dm755 gori "$out/bin/gori"
      runHook postInstall
    '';
    meta = {
      description = "Terminal HTTP intercepting proxy and pentesting toolkit";
      homepage = "https://github.com/hahwul/gori";
      license = lib.licenses.asl20;
      mainProgram = "gori";
      platforms = lib.platforms.linux;
    };
  }
