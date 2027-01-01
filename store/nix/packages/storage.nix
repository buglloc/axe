{
  mkNixpkgsBinary,
  buildPkgs,
  linuxSystems,
  portableSystems,
  staticSetFor,
  packageSetFor,
  goDarwin,
  targetStrip,
  axePortableCaBundle,
  ...
}: let
  resticPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "restic";
          subPackage = "./cmd/restic";
        }
      else (packageSetFor target targetPkgs).restic
    ).overrideAttrs (final: old: {
      version = "0.20.0";
      src = buildPkgs.fetchFromGitHub {
        owner = "restic";
        repo = "restic";
        rev = "v${final.version}";
        hash = "sha256-gw6lxLeuD33KGpUurYERK4AgntBHe38lmG6coQlFIR0=";
      };
      vendorHash = "sha256-0X3DE/thqkDe0dKLboz9YrN5xTMwroovEbmjq2PNyek=";
      outputs = ["out"];
      env = (old.env or {}) // {CGO_ENABLED = 0;};
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      patches = [../patches/restic-embedded-ca.patch];
      checkFlags = (old.checkFlags or []) ++ ["-skip=TestRestoreWithPermissionFailure"];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} cmd/restic/axe-ca-bundle.pem
        '';
      postInstall = "";
    });
  fioMinimal = staticSet: let
    canExecute = staticSet.stdenv.buildPlatform.canExecute staticSet.stdenv.hostPlatform;
  in
    (staticSet.fio.override {
      withGnuplot = false;
      withLibnbd = false;
    }).overrideAttrs
    (final: old: {
      version = "3.43";
      src = buildPkgs.fetchFromGitHub {
        owner = "axboe";
        repo = "fio";
        tag = "fio-${final.version}";
        hash = "sha256-5/3Q4ObLIxL2EukxGzujrN6n7kagjI8WYZYDkmYH4cE=";
      };
      patches = [];
      outputs = ["out"];
      buildInputs =
        [
          staticSet.libaio
          staticSet.zlib
        ]
        ++ buildPkgs.lib.optional canExecute staticSet.cunit;
      nativeBuildInputs = [staticSet.buildPackages.pkg-config];
      pythonPath = [];
      propagatedBuildInputs = [];
      dontAddPrefix = true;
      configureFlags =
        (old.configureFlags or [])
        ++ [
          "--prefix=/usr"
          "--build-static"
        ];
      postPatch = "";
      buildFlags =
        ["fio"]
        ++ buildPkgs.lib.optional canExecute "unittests/unittest";
      doCheck = canExecute;
      installPhase = ''
        runHook preInstall
        install -Dm755 fio "$out/bin/fio"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
    });
  rsyncDarwin = staticSet:
    staticSet.rsync.overrideAttrs (_: {
      outputs = ["out"];
      doCheck = false;
      nativeCheckInputs = [];
      doInstallCheck = false;
      installPhase = ''
        runHook preInstall
        install -Dm755 rsync "$out/bin/rsync"
        ${targetStrip staticSet} -s "$out/bin/rsync"
        runHook postInstall
      '';
      postInstall = "";
      postFixup = "";
    });

  s5cmdPackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "s5cmd";
          subPackage = ".";
        }
      else (packageSetFor target targetPkgs).s5cmd
    ).overrideAttrs (old: {
      outputs = ["out"];
      env = (old.env or {}) // {CGO_ENABLED = 0;};
      ldflags = (old.ldflags or []) ++ ["-linkmode=internal"];
      patches = (old.patches or []) ++ [../patches/s5cmd-embedded-ca.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} axe-ca-bundle.pem
        '';
    });

  rclonePackageFor = target: targetPkgs:
    (
      if target == "aarch64-darwin"
      then
        goDarwin {
          package = "rclone";
          subPackage = ".";
        }
      else (packageSetFor target targetPkgs).rclone.override {enableCmount = false;}
    ).overrideAttrs
    (old: {
      ldflags = old.ldflags ++ ["-linkmode=internal"];
      outputs = ["out"];
      buildInputs = [];
      env =
        (old.env or {})
        // {
          CGO_ENABLED = 0;
          GO_EXTLINK_ENABLED = 0;
        };
      tags = ["noselfupdate"];
      patches = (old.patches or []) ++ [../patches/rclone-axe-defaults.patch];
      postPatch =
        (old.postPatch or "")
        + ''
          cp ${axePortableCaBundle} axe-ca-bundle.pem
        '';
      postConfigure = ''
        rm -r cmd/gui cmd/selfupdate cmd/selfupdate_enabled.go \
          cmd/selfupdate_disabled.go
        export GOFLAGS="$GOFLAGS -tags=noselfupdate"
      '';
      postInstall = "";
      postFixup = "";
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });
in {
  restic = mkNixpkgsBinary {
    name = "restic";
    synopsis = "Back up and restore files in encrypted repositories";
    systems = portableSystems;
    packageFor = resticPackageFor;
  };
  fio = mkNixpkgsBinary {
    name = "fio";
    synopsis = "Benchmark and verify storage I/O workloads";
    systems = linuxSystems;
    packageFor = target: targetPkgs: fioMinimal (staticSetFor target targetPkgs);
  };

  rsync = mkNixpkgsBinary {
    name = "rsync";
    synopsis = "Synchronize files efficiently between local and remote paths";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    packageFor = target: targetPkgs: let
      packageSet = staticSetFor target targetPkgs;
    in
      (
        if target == "aarch64-darwin"
        then rsyncDarwin packageSet
        else packageSet.rsync
      ).overrideAttrs (final: old: {
        version = "3.5.3";
        src = buildPkgs.fetchurl {
          url = "https://download.samba.org/pub/rsync/src/rsync-${final.version}.tar.gz";
          hash = "sha256-Xnv1gXRuibzrjwfuBzfo5QfOhQKpOTVKJNoUEcTchEY=";
        };
        # Darwin's static set propagates libidn2; configure needs it as a direct input.
        buildInputs =
          (old.buildInputs or [])
          ++ buildPkgs.lib.optional (target == "aarch64-darwin") packageSet.libidn2;
        nativeBuildInputs = (old.nativeBuildInputs or []) ++ [packageSet.buildPackages.pkg-config];
        nativeCheckInputs =
          (old.nativeCheckInputs or [])
          ++ buildPkgs.lib.optionals (target != "aarch64-darwin") [
            buildPkgs.glibc.bin
            buildPkgs.gitMinimal
            buildPkgs.acl
            buildPkgs.attr
          ];
        preBuild = buildPkgs.lib.optionalString (target != "aarch64-darwin") ''
          substituteInPlace Makefile \
            --replace-fail 'T_ACL_OBJ = t_acl.o lib/acl.o' 'T_ACL_OBJ = t_acl.o lib/acl.o lib/snprintf.o'
          patchShebangs testsuite/runtests.py support/rrsync rsync-ssl
          substituteInPlace \
            testsuite/tests/daemon/daemon-name-converter-{empty-response,newline}.py \
            testsuite/tests/rrsync/rrsync-{sender-parent-pin,symlink,receiver-file-arg}.py \
            --replace-fail '#!/usr/bin/env python3' '#!${buildPkgs.python3}/bin/python3'
          substituteInPlace testsuite/tests/transfer/rsync-ssl{,-openssl-ip}.py \
            --replace-fail '#!/usr/bin/env bash' '#!${buildPkgs.stdenv.shell}'
        '';
        preCheck =
          (old.preCheck or "")
          + buildPkgs.lib.optionalString (target != "aarch64-darwin") ''
            # Static binaries cannot load LD_PRELOAD hooks.
            for test in $(grep -lE "features=.*'(linux_)?interpose'" testsuite/tests/*/*.py); do
              RSYNC_EXCLUDE+=",$(basename "$test" .py)"
            done
            # The Nix sandbox denies setuid chmod and may lack filesystem xattrs.
            RSYNC_EXCLUDE+=,file-types-symlink-traversal,file-types-version-mix
            if ! setfattr -n user.test -v yes "$TMPDIR"; then
              RSYNC_EXCLUDE+=,backup-deleted-directory-attributes,backup-incremental,backup-readonly-xattr,batch-flag-mismatch
              RSYNC_EXCLUDE+=,devices-fake,fake-super-destination-mode,id-map-range,symlink-exclude-xattr,xattrs-existing
            fi
          '';
        preConfigure =
          (old.preConfigure or "")
          + ''
            export LIBS="$("$PKG_CONFIG" --static --libs libidn2) ''${LIBS:-}"
          '';
      });
    darwinSystemLibraries = [
      "libiconv.2.dylib"
      "libz.dylib"
    ];
  };

  rclone = mkNixpkgsBinary {
    name = "rclone";
    synopsis = "Copy and synchronize files with remote storage";
    systems = portableSystems;
    packageFor = rclonePackageFor;
  };

  s5cmd = mkNixpkgsBinary {
    name = "s5cmd";
    synopsis = "Copy and manage S3 objects with parallel batch operations";
    systems = portableSystems;
    packageFor = s5cmdPackageFor;
  };

  findmnt = mkNixpkgsBinary {
    name = "findmnt";
    synopsis = "Find and describe mounted filesystems";
    systems = linuxSystems;
    packageFor = system: pkgs: (staticSetFor system pkgs).util-linuxMinimal;
  };
}
