{
  mkNixpkgsBinary,
  mkNixpkgsPackage,
  mkUpstreamBinaries,
  pkgsFor,
  buildPkgs,
  axeOpenSslCaBundle,
  axePortableCaBundle,
  linuxSystems,
  portableSystems,
  staticSetFor,
  packageSetFor,
  targetStrip,
  goDarwin,
  disableCdncheckIPv6Probe,
  ...
} @ helpers: let
  libpcapMinimal = staticSet: staticSet.libpcap.override {withBluez = false;};
  tsharkMinimal = import ./network/wireshark.nix (helpers // {inherit libpcapMinimal;});
  usqlTags = ["no_drivers" "libpq" "mysql" "moderncsqlite" "clickhouse"];
  usqlPackageFor = target: targetPkgs: let
    darwin = target == "aarch64-darwin";
    packageSet =
      if darwin
      then buildPkgs
      else packageSetFor target targetPkgs;
    usql =
      if darwin
      then
        goDarwin {
          package = "usql";
          subPackage = ".";
        }
      else packageSet.usql;
  in
    (usql.override {buildGo126Module = packageSet.buildGo127Module;}).overrideAttrs (final: old: {
      version = "0.22.2";
      src = buildPkgs.fetchFromGitHub {
        owner = "xo";
        repo = "usql";
        tag = "v${final.version}";
        hash = "sha256-qLhJsdE8EFoVLwZWLqNp9y+aCXkbsfZuVxGhxCBp2k0=";
      };
      proxyVendor = false;
      vendorHash = "sha256-BN3fUIy80aCdig9rL0u0Hzt5BetenSRwb8WnLcWIG2o=";
      outputs = ["out"];
      buildInputs = [];
      propagatedBuildInputs = [];
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          GO_EXTLINK_ENABLED = 0;
        }
        # goDarwin does not pass the buildGoModule tags argument to go build.
        // buildPkgs.lib.optionalAttrs darwin {
          GOFLAGS = "${old.env.GOFLAGS or ""} -tags=${buildPkgs.lib.concatStringsSep "," usqlTags}";
        };
      tags = usqlTags;
      subPackages = ["."];
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      postConfigure =
        (old.postConfigure or "")
        + ''
          chmod u+w vendor/github.com/lib/pq{,/ssl.go}
          patch -p1 < ${../patches/usql-bundled-roots.patch}
          cp ${axePortableCaBundle} vendor/github.com/lib/pq/axe-ca-bundle.pem
        '';
      postInstall = "";
      doCheck = false;
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });

  valkeyCliMinimal = staticSet:
    (staticSet.valkey.override {
      tlsSupport = true;
      withSystemd = false;
      openssl = portableOpenSsl staticSet;
    }).overrideAttrs (final: old: {
      version = "9.2.2";
      src = buildPkgs.fetchFromGitHub {
        owner = "valkey-io";
        repo = "valkey";
        tag = final.version;
        hash = "sha256-hGtcm02Ir8xRULg/vBD0p4uqZT3qyOAfSiY8O57uF0I=";
      };
      outputs = ["out"];
      nativeBuildInputs = (old.nativeBuildInputs or []) ++ [buildPkgs.xxd];
      makeFlags = (old.makeFlags or []) ++ ["BUILD_TLS=yes" "USE_SYSTEMD=no"];
      patches = (old.patches or []) ++ [../patches/valkey-cli-bundled-roots.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          xxd -i < ${axePortableCaBundle} > src/axe-ca-bundle.inc
        '';
      installPhase = ''
        runHook preInstall
        install -Dm755 src/valkey-cli "$out/bin/valkey-cli"
        ${targetStrip staticSet} -s "$out/bin/valkey-cli"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
      doCheck = false;
      doInstallCheck = false;
      nativeCheckInputs = [];
      nativeInstallCheckInputs = [];
    });

  iproute2PackageFor = target: targetPkgs: let
    staticSet = staticSetFor target targetPkgs;
  in
    staticSet.iproute2.overrideAttrs (final: old: {
      version = "7.4.0";
      src = buildPkgs.fetchurl {
        url = "mirror://kernel/linux/utils/net/iproute2/iproute2-${final.version}.tar.xz";
        hash = "sha256-Su7JLhmX6KAe1n3TZ38kPdjENC+XLoLnzVff2tkuwlA=";
      };
      outputs = ["out"];
      buildInputs = [staticSet.libmnl];
      buildFlags = old.buildFlags ++ ["SUBDIRS=lib ip misc"];
      installPhase = ''
        runHook preInstall
        install -Dm755 ip/ip misc/ss -t "$out/bin"
        runHook postInstall
      '';
      postInstall = "";
    });

  darwinOpenSshLibraries = [
    "libedit.3.dylib"
    "libresolv.9.dylib"
    "libutil.dylib"
    "libz.dylib"
  ];

  opensshClientMinimal = packageSet:
    (packageSet.openssh.override {
      withLdns = false;
      withLinuxMemlock = false;
    }).overrideAttrs
    (final: old: {
      version = "10.7p2";
      src = buildPkgs.fetchurl {
        url = "https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-${final.version}.tar.gz";
        hash = "sha256-FvkQB64LlzC6+qLV8uzwheA+gV0sQoPDJbS/uyDRJGA=";
      };
      outputs = ["out"];
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--prefix=/usr"
          "--sysconfdir=/etc/ssh"
        ];
      patches =
        builtins.filter (
          patch:
            !(builtins.elem (patch.name or (builtins.baseNameOf (toString patch))) [
              "locale_archive.patch"
              "openssh-auth-passwd-include-stdlib.patch"
            ])
        ) (old.patches or [])
        ++ [../patches/openssh-axe-defaults.patch];
      buildPhase = ''
        runHook preBuild
        make SSH_PROGRAM=ssh ssh scp sftp ssh-add ssh-agent ssh-keygen ssh-keyscan
        runHook postBuild
      '';
      installPhase = ''
        runHook preInstall
        install -Dm755 ssh scp sftp ssh-add ssh-agent ssh-keygen ssh-keyscan -t "$out/bin"
        ${targetStrip packageSet} -s "$out/bin/ssh" "$out/bin/scp" "$out/bin/sftp" "$out/bin/ssh-add" "$out/bin/ssh-agent" "$out/bin/ssh-keygen" "$out/bin/ssh-keyscan"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
      doCheck = false;
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });

  opensshPackageFor = target: targetPkgs:
    if target == "aarch64-darwin"
    then opensshClientMinimal (staticSetFor target targetPkgs)
    else if target == "aarch64-linux"
    then opensshClientMinimal buildPkgs.pkgsCross.aarch64-multiplatform-musl.pkgsStatic
    else opensshClientMinimal targetPkgs.pkgsStatic;

  naabuVersion = "2.8.0";
  naabuSource = buildPkgs.fetchFromGitHub {
    owner = "projectdiscovery";
    repo = "naabu";
    tag = "v${naabuVersion}";
    hash = "sha256-BAfO77rb6ZfQToROFUXJhswr8Dc3IGoNEKhn8Guviw4=";
  };
  naabuPatches = [
    ../patches/naabu-disable-updates.patch
    ../patches/naabu-fully-static.patch
  ];
  naabuVendorHash = "sha256-4OPbrlU7szXngipwL6QK4t6y4xZSLIZASqCf4/SrTQA=";
  naabuMinimal = staticSet:
    disableCdncheckIPv6Probe (
      staticSet.naabu.overrideAttrs (old: {
        version = naabuVersion;
        src = naabuSource;
        patches = (old.patches or []) ++ naabuPatches;
        vendorHash = naabuVendorHash;
        buildInputs = [];
        env = (old.env or {}) // {CGO_ENABLED = 0;};
        ldflags = (old.ldflags or []) ++ ["-w"];
        doCheck = staticSet.stdenv.buildPlatform.canExecute staticSet.stdenv.hostPlatform;
        checkPhase = ''
          runHook preCheck
          go test ./pkg/runner ./pkg/scan \
            -run '^(TestCheckConnectErrors.*|TestCheckRawWriteErrors.*|TestAddTargetScopedIPv6.*|TestLinuxCaptureFilter|TestConnectHostAddsLinkLocalZoneFromInterface|TestWriteWithConn6UsesSourceAndInterface)$'
          runHook postCheck
        '';
      })
    );

  # Darwin capture loads the system libpcap dynamically without CGO.
  naabuDarwin = disableCdncheckIPv6Probe (
    (goDarwin {
      package = "naabu";
      subPackage = "./cmd/naabu";
    }).overrideAttrs
    (old: {
      version = naabuVersion;
      src = naabuSource;
      patches = (old.patches or []) ++ naabuPatches;
      vendorHash = naabuVendorHash;
    })
  );

  grpcurlPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "grpcurl";
          subPackage = "./cmd/grpcurl";
        }
      else (packageSetFor target targetPkgs).grpcurl
    ).overrideAttrs
    (old: {
      patches = (old.patches or []) ++ [../patches/grpcurl-bundled-roots.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} axe-ca-bundle.pem
        '';
    });

  curlMinimal = staticSet:
    (staticSet.curlMinimal.override {
      brotliSupport = false;
      c-aresSupport = false;
      gssSupport = false;
      http3Support = false;
      idnSupport = false;
      ldapSupport = false;
      opensslSupport = true;
      pslSupport = false;
      scpSupport = false;
      rustlsSupport = false;
      websocketSupport = false;
      zstdSupport = false;
    }).overrideAttrs
    (old: {
      outputs = ["out"];
      separateDebugInfo = false;
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--prefix=/usr"
          "--disable-alt-svc"
          "--disable-dict"
          "--disable-docs"
          "--disable-ftp"
          "--disable-gopher"
          "--disable-hsts"
          "--disable-imap"
          "--disable-ipfs"
          "--disable-libcurl-option"
          "--disable-mqtt"
          "--disable-pop3"
          "--disable-rtsp"
          "--disable-smb"
          "--disable-smtp"
          "--disable-telnet"
          "--disable-tftp"
          "--without-ca-bundle"
          "--without-ca-fallback"
          "--without-ca-path"
          "--with-ca-embed=${axeOpenSslCaBundle}"
        ];
      postInstall = "";
      postFixup =
        (old.postFixup or "")
        + ''
          sed -i 's|/nix/store/|/non/store/|g' "$out/bin/curl"
        '';
      installPhase = ''
        runHook preInstall
        make -C src install-binPROGRAMS bindir="$out/bin"
        ${targetStrip staticSet} -s "$out/bin/curl"
        runHook postInstall
      '';
    });

  xhMinimal = packageSet:
    (packageSet.xh.override {
      withNativeTls = false;
    }).overrideAttrs
    (final: old: {
      version = "0.26.4";
      src = buildPkgs.fetchFromGitHub {
        owner = "ducaale";
        repo = "xh";
        tag = "v${final.version}";
        hash = "sha256-xHoRfhNii+to2JK5Ihs+Uwyz3fXMTj9U+40p5eob/yM=";
      };
      cargoHash = "sha256-WO/1tNv1046g/b6RB5vqdLBxpxCyECth7iItsg5hWTk=";
      patches =
        (old.patches or [])
        ++ [
          ../patches/xh-bundled-roots.patch
          ../patches/xh-rustls-ring.patch
        ];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} src/axe-ca-bundle.pem
        '';
      # The ring provider needs no AWS-LC, and onig_sys builds its bundled
      # Oniguruma as a static archive for syntect on every target.
      buildInputs = [];
      propagatedBuildInputs = [];
      env =
        builtins.removeAttrs (old.env or {}) ["OPENSSL_NO_VENDOR"]
        // buildPkgs.lib.optionalAttrs packageSet.stdenv.hostPlatform.isLinux {
          RUSTFLAGS = (old.env.RUSTFLAGS or "") + " -C relocation-model=static";
        };
      preBuild =
        (old.preBuild or "")
        + ''
          export RUSTONIG_SYSTEM_LIBONIG=0
        '';
      buildNoDefaultFeatures = true;
      buildFeatures = ["rustls"];
      outputs = ["out"];
      postInstall = "";
      doInstallCheck = packageSet.stdenv.buildPlatform.canExecute packageSet.stdenv.hostPlatform;
      postInstallCheck = ''
        # Offline mode still builds the TLS client; --help would miss a missing provider.
        PATH=/nonexistent "$out/bin/xh" --ignore-stdin --offline https://example.test/ > /dev/null
      '';
      nativeInstallCheckInputs = [];
    });

  websocatMinimal = staticSet:
    (staticSet.websocat.override {
      openssl = portableOpenSsl staticSet;
    }).overrideAttrs (old: {
      env =
        (old.env or {})
        // {
          OPENSSL_STATIC = "1";
          PKG_CONFIG_ALL_STATIC = "1";
        };
      postPatch =
        (old.postPatch or "")
        + ''
              cp ${axePortableCaBundle} src/axe-ca-bundle.pem
              substituteInPlace src/ssl_peer.rs \
                --replace-fail 'let mut b = TlsConnector::builder();' \
                  'let mut b = tls_connector_builder()?;'
              substituteInPlace src/ws_client_peer.rs \
                --replace-fail 'let mut builder_ = super::ssl_peer::native_tls::TlsConnector::builder();' \
                  'let mut builder_ = super::ssl_peer::tls_connector_builder()?;'
              cat >> src/ssl_peer.rs <<'EOF'

          pub(super) fn tls_connector_builder() -> native_tls::Result<native_tls::TlsConnectorBuilder> {
              let mut builder = TlsConnector::builder();
              for pem in include_str!("axe-ca-bundle.pem").split_inclusive("-----END CERTIFICATE-----") {
                  if pem.contains("-----BEGIN CERTIFICATE-----") {
                      builder.add_root_certificate(native_tls::Certificate::from_pem(pem.as_bytes())?);
                  }
              }
              Ok(builder)
          }
          EOF
        '';
      outputs = ["out"];
      postInstall = "";
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });

  nmapMinimal = {
    packageSet,
    dependencySet,
    useBundledLibraries ? false,
  }: let
    libpcap = libpcapMinimal dependencySet;
  in
    (packageSet.nmap.override {
      withLua = true;
      inherit libpcap;
      openssl = dependencySet.openssl;
      lua5_4 = dependencySet.lua5_4;
      pcre2 = dependencySet.pcre2;
      libssh2 = dependencySet.libssh2;
      zlib = dependencySet.zlib;
    }).overrideAttrs
    (old: {
      version = "7.993";
      src = buildPkgs.fetchurl {
        url = "https://nmap.org/dist/nmap-7.993.tar.bz2";
        hash = "sha256-Jw5V8EkVv87LXbj+uVnUxbqGpIwJRSCk8cB1ceHHnFk=";
      };
      patches = [];
      enableParallelBuilding = false;
      outputs = ["out"];
      configureFlags =
        (
          if useBundledLibraries
          then
            builtins.filter
            (flag: builtins.match "--with-liblua=.*" flag == null)
            (old.configureFlags or [])
          else (old.configureFlags or [])
        )
        ++ [
          "--prefix=/usr"
          "--disable-nls"
          "--without-ndiff"
          "--without-nping"
          "--without-zenmap"
        ]
        ++ (
          if useBundledLibraries
          then ["--with-liblua=included"]
          else []
        );
      buildInputs =
        if useBundledLibraries
        then [
          dependencySet.pcre2
          dependencySet.libssh2
          libpcap
          dependencySet.openssl
          dependencySet.zlib
        ]
        else old.buildInputs;
      postPatch =
        (old.postPatch or "")
        + ''
          substituteInPlace services.cc \
            --replace-fail '  ratio_format = 0;' $'  ratio_format = 0;\n  services_initialized = 1;\n  return 0;'
        '';
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
      postInstall = "";
      postFixup = "";
      installPhase = ''
        runHook preInstall
        install -Dm755 nmap "$out/bin/nmap"
        install -Dm755 ncat/ncat "$out/bin/ncat"
        ${targetStrip packageSet} -x -s "$out/bin/nmap" "$out/bin/ncat"
        mkdir -p "$out/share/nmap/scripts" "$out/share/nmap/nselib"
        install -m 644 nse_main.lua "$out/share/nmap/"
        install -m 644 scripts/script.db scripts/*.nse "$out/share/nmap/scripts/"
        install -m 644 nselib/*.lua "$out/share/nmap/nselib/"
        cp -a nselib/data "$out/share/nmap/nselib/"
        install -m 644 nmap-services nmap-rpc nmap-os-db nmap-service-probes \
          nmap-protocols nmap-mac-prefixes "$out/share/nmap/"

        ${packageSet.buildPackages.perl}/bin/perl -0pi -e 's{/nix/store/}{/usr/local/}g' \
          "$out/bin/nmap" "$out/bin/ncat"
        if grep -R -a -Fq /nix/store/ "$out"; then
          echo "nmap: packaged tree contains a /nix/store reference" >&2
          exit 1
        fi
        runHook postInstall
      '';
    });

  # Darwin uses its native stdenv while third-party libraries stay static.
  # Bundled Lua and liblinear avoid store-backed dylibs without pkgsStatic's
  # cross-style compiler name.
  nmapPackageFor = target: targetPkgs: let
    dependencySet = staticSetFor target targetPkgs;
    packageSet =
      if target == "aarch64-darwin"
      then targetPkgs
      else dependencySet;
  in
    nmapMinimal {
      inherit packageSet dependencySet;
      useBundledLibraries = target == "aarch64-darwin";
    };

  masscanMinimal = staticSet:
    (staticSet.masscan.override {
      libpcap = staticSet.libpcap;
    }).overrideAttrs (old: {
      outputs = ["out"];
      nativeBuildInputs = [];
      buildInputs = [staticSet.libpcap];
      makeFlags =
        (old.makeFlags or [])
        ++ [
          "LDFLAGS=-L${staticSet.libpcap.lib}/lib -lpcap"
        ];
      postInstall = "";
      installPhase = ''
        runHook preInstall
        install -Dm755 bin/masscan "$out/bin/masscan"
        ${targetStrip staticSet} -s "$out/bin/masscan"
        runHook postInstall
      '';
      doInstallCheck = false;
      installCheckPhase = "";
    });

  portableOpenSsl = staticSet:
    staticSet.openssl.overrideAttrs (old: {
      postPatch =
        (old.postPatch or "")
        + ''
          substituteInPlace Configurations/unix-Makefile.tmpl \
            --replace-fail 'OPENSSLDIR="\"$(OPENSSLDIR)\""' 'OPENSSLDIR="\"/etc/ssl\""' \
            --replace-fail 'ENGINESDIR="\"$(ENGINESDIR)\""' 'ENGINESDIR="\"/usr/lib/engines\""' \
            --replace-fail 'MODULESDIR="\"$(MODULESDIR)\""' 'MODULESDIR="\"/usr/lib/ossl-modules\""'
        '';
    });

  digMinimal = staticSet: let
    openssl = portableOpenSsl staticSet;
  in
    (staticSet.bind.override {
      enableGSSAPI = false;
      inherit openssl;
    }).overrideAttrs (final: old: {
      version = "9.20.32";
      src = buildPkgs.fetchurl {
        url = "https://downloads.isc.org/isc/bind9/${final.version}/bind-${final.version}.tar.xz";
        hash = "sha256-MJsazdgs99oNQ8LUttmVpB+HZN7J338hSs3XQRmbvzw=";
      };
      outputs = ["out"];
      nativeBuildInputs = (old.nativeBuildInputs or []) ++ [buildPkgs.xxd];
      buildInputs = [
        staticSet.libcap
        staticSet.libidn2
        staticSet.liburcu
        staticSet.libuv
        staticSet.nghttp2
        staticSet.zlib
        openssl
      ];
      patches = (old.patches or []) ++ [../patches/bind-dig-static-portable.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          xxd -i < ${axePortableCaBundle} > lib/isc/axe_ca_bundle.inc
        '';
      configureFlags =
        [
          "--prefix=/usr"
          "--sysconfdir=/etc"
          "--localstatedir=/var"
          "--enable-static"
          "--disable-shared"
          "--disable-dnstap"
          "--disable-geoip"
          "--without-gssapi"
          "--without-lmdb"
          "--without-libxml2"
          "--without-json-c"
          "--without-readline"
          "--without-jemalloc"
          "--without-cmocka"
          "--with-libidn2"
          "--with-libnghttp2=yes"
          "--with-zlib=yes"
        ]
        ++ buildPkgs.lib.optional (
          staticSet.stdenv.hostPlatform != staticSet.stdenv.buildPlatform
        ) "BUILD_CC=$(CC_FOR_BUILD)";
      buildPhase = ''
        runHook preBuild
        make -C lib -j"$NIX_BUILD_CORES"
        make -C bin/dig -j"$NIX_BUILD_CORES" dig
        runHook postBuild
      '';
      installPhase = ''
        runHook preInstall
        install -Dm755 bin/dig/dig "$out/bin/dig"
        ${targetStrip staticSet} -s "$out/bin/dig"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
      doCheck = false;
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });

  ethtoolMinimal = staticSet:
    staticSet.ethtool.overrideAttrs (old: {
      outputs = ["out"];
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--prefix=/usr"
          "--without-bash-completion-dir"
        ];
      installPhase = ''
        runHook preInstall
        install -Dm755 ethtool "$out/bin/ethtool"
        ${targetStrip staticSet} -s "$out/bin/ethtool"
        runHook postInstall
      '';
      postInstall = "";
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });
in {
  caddy = import ./network/caddy.nix helpers;
  zgrab2 = import ./network/zgrab2.nix helpers;
  zdns = import ./network/zdns.nix helpers;

  tcpdump = mkNixpkgsBinary {
    name = "tcpdump";
    synopsis = "Capture and inspect network packets";
    systems = portableSystems;
    packageFor = target: targetPkgs: (staticSetFor target targetPkgs).tcpdump;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = ["libpcap.A.dylib"];
  };

  tshark = mkNixpkgsBinary {
    name = "tshark";
    synopsis = "Analyze network captures from the command line";
    systems = linuxSystems;
    packageFor = target: targetPkgs: tsharkMinimal (staticSetFor target targetPkgs);
    rewriteBuildConfigurationPaths = true;
  };

  dumpcap = mkNixpkgsBinary {
    name = "dumpcap";
    synopsis = "Capture packets for Wireshark command-line tools";
    systems = linuxSystems;
    packageFor = target: targetPkgs: tsharkMinimal (staticSetFor target targetPkgs);
    rewriteBuildConfigurationPaths = true;
  };

  ip = mkNixpkgsBinary {
    name = "ip";
    synopsis = "Inspect and configure Linux networking";
    systems = linuxSystems;
    packageFor = iproute2PackageFor;
    rewriteBuildConfigurationPaths = true;
  };

  ss = mkNixpkgsBinary {
    name = "ss";
    synopsis = "Inspect sockets and network connections";
    systems = linuxSystems;
    packageFor = iproute2PackageFor;
    rewriteBuildConfigurationPaths = true;
  };

  socat = mkNixpkgsBinary {
    name = "socat";
    synopsis = "Relay bidirectional data between sockets and streams";
    systems = portableSystems;
    packageFor = target: targetPkgs: (staticSetFor target targetPkgs).socat;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = [
      "libresolv.9.dylib"
      "libutil.dylib"
    ];
  };

  websocat = mkNixpkgsBinary {
    name = "websocat";
    synopsis = "Relay data between WebSockets and streams";
    systems = linuxSystems;
    packageFor = target: targetPkgs: websocatMinimal (staticSetFor target targetPkgs);
  };

  openssh = mkNixpkgsBinary {
    name = "ssh";
    synopsis = "Connect securely to remote hosts with OpenSSH";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  scp = mkNixpkgsBinary {
    name = "scp";
    synopsis = "Copy files securely between hosts with OpenSSH";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  sftp = mkNixpkgsBinary {
    name = "sftp";
    synopsis = "Transfer files through OpenSSH SFTP";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  ssh-add = mkNixpkgsBinary {
    name = "ssh-add";
    synopsis = "Add OpenSSH private keys to an authentication agent";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    packageFor = opensshPackageFor;
  };

  ssh-agent = mkNixpkgsBinary {
    name = "ssh-agent";
    synopsis = "Hold OpenSSH private keys for authenticated sessions";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  ssh-keygen = mkNixpkgsBinary {
    name = "ssh-keygen";
    synopsis = "Generate and manage OpenSSH authentication keys";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  ssh-keyscan = mkNixpkgsBinary {
    name = "ssh-keyscan";
    synopsis = "Collect OpenSSH host public keys";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = darwinOpenSshLibraries;
    packageFor = opensshPackageFor;
  };

  curl = mkNixpkgsBinary {
    name = "curl";
    synopsis = "Rock solid HTTP client";
    systems = portableSystems;
    packageFor = target: targetPkgs: curlMinimal (staticSetFor target targetPkgs);
  };

  grpcurl = mkNixpkgsBinary {
    name = "grpcurl";
    synopsis = "Call and inspect gRPC services";
    systems = portableSystems;
    packageFor = grpcurlPackageFor;
  };

  xh = mkNixpkgsBinary {
    name = "xh";
    synopsis = "Fancy HTTP client";
    systems = portableSystems;
    packageFor = target: targetPkgs: xhMinimal (packageSetFor target targetPkgs);
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = ["libiconv.2.dylib"];
  };

  ncat = mkNixpkgsBinary {
    name = "ncat";
    aliases = ["nc"];
    synopsis = "Connect, listen, redirect, and proxy network traffic";
    systems = portableSystems;
    packageFor = nmapPackageFor;
  };

  naabu = mkNixpkgsBinary {
    name = "naabu";
    synopsis = "Scan hosts for open ports";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    packageFor = target: targetPkgs:
      if target == "aarch64-darwin"
      then naabuDarwin
      else naabuMinimal (packageSetFor target targetPkgs);
  };

  nmap = mkNixpkgsPackage {
    name = "nmap";
    synopsis = "Discover hosts and audit network services with NSE scripting";
    systems = portableSystems;
    packageFor = nmapPackageFor;
    entrypoint = "bin/nmap";
  };

  httpx = mkNixpkgsBinary {
    name = "httpx";
    synopsis = "Probe HTTP services and identify live web targets";
    systems = portableSystems;
    packageFor = target: targetPkgs: let
      packageSet = packageSetFor target targetPkgs;
      version = "1.13.1";
    in
      disableCdncheckIPv6Probe (
        (
          if target == "aarch64-darwin"
          then
            goDarwin {
              package = "httpx";
              subPackage = "./cmd/httpx";
              buildGoModule = buildPkgs.buildGo127Module;
            }
          else packageSet.httpx.override {buildGoModule = packageSet.buildGo127Module;}
        ).overrideAttrs
        (old: {
          inherit version;
          src = buildPkgs.fetchFromGitHub {
            owner = "projectdiscovery";
            repo = "httpx";
            tag = "v${version}";
            hash = "sha256-r+2FfLsEDLLNq9g3QnxuYJmJC8faM1mZFb69gFxAFas=";
          };
          vendorHash = "sha256-XMfEuJULKRSIHx/Tlze+K96K5TY+7zLIezjsB/kHsEE=";
          patches = (old.patches or []) ++ [../patches/httpx-axe-defaults.patch];
        })
      );
  };

  subfinder = mkNixpkgsBinary {
    name = "subfinder";
    synopsis = "Enumerate subdomains from passive and active sources";
    systems = portableSystems;
    packageFor = target: targetPkgs:
      disableCdncheckIPv6Probe (
        if target == "aarch64-darwin"
        then
          goDarwin {
            package = "subfinder";
            subPackage = "./cmd/subfinder";
          }
        else (packageSetFor target targetPkgs).subfinder
      );
  };

  dnsx = mkNixpkgsBinary {
    name = "dnsx";
    synopsis = "Resolve and enumerate DNS records";
    systems = portableSystems;
    packageFor = target: targetPkgs:
      disableCdncheckIPv6Probe (
        (
          if target == "aarch64-darwin"
          then
            goDarwin {
              package = "dnsx";
              subPackage = "./cmd/dnsx";
            }
          else (packageSetFor target targetPkgs).dnsx
        ).overrideAttrs
        (old: {
          patches = (old.patches or []) ++ [../patches/dnsx-disable-automatic-update-check.patch];
        })
      );
  };

  usql = mkNixpkgsBinary {
    name = "usql";
    synopsis = "Query PostgreSQL, MySQL, SQLite, and ClickHouse databases";
    systems = portableSystems;
    packageFor = usqlPackageFor;
  };

  valkey-cli = mkNixpkgsBinary {
    name = "valkey-cli";
    synopsis = "Connect to Valkey and Redis-compatible servers";
    systems = linuxSystems;
    packageFor = target: targetPkgs: valkeyCliMinimal (staticSetFor target targetPkgs);
  };

  yc = let
    version = "1.54.0";
    base = "https://storage.yandexcloud.net/yandexcloud-yc/release/${version}";
  in
    mkUpstreamBinaries {
      name = "yc";
      inherit version;
      synopsis = "Manage Yandex Cloud resources";
      sources = {
        x86_64-linux = {
          url = "${base}/linux/amd64/yc";
          hash = "sha256-rR13ZKIwSSTKX9cCu385LdK8zdkJe/cXaMqQXVCaJuY=";
        };
        aarch64-linux = {
          url = "${base}/linux/arm64/yc";
          hash = "sha256-9zcqHiGN3q1BHMAM3kfZ1v3vA77GHu2/HrXf5YjoPhw=";
          buildSystem = "x86_64-linux";
        };
        aarch64-darwin = {
          url = "${base}/darwin/arm64/yc";
          hash = "sha256-0cypnjZCMSwtUj4iyKbHO4DDAR4jFOAnCG0seznsSrU=";
          buildSystem = "x86_64-linux";
        };
      };
    };

  masscan = mkNixpkgsBinary {
    name = "masscan";
    synopsis = "Scan large networks for open ports at high speed";
    systems = linuxSystems;
    packageFor = target: targetPkgs: masscanMinimal (staticSetFor target targetPkgs);
  };

  dig = mkNixpkgsBinary {
    name = "dig";
    synopsis = "Query DNS records with the BIND DNS client";
    systems = linuxSystems;
    packageFor = target: targetPkgs: digMinimal (staticSetFor target targetPkgs);
  };

  ethtool = mkNixpkgsBinary {
    name = "ethtool";
    synopsis = "Inspect and configure Linux network device parameters";
    systems = linuxSystems;
    packageFor = target: targetPkgs: ethtoolMinimal (staticSetFor target targetPkgs);
  };
}
