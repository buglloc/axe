{
  mkNixpkgsBinary,
  buildPkgs,
  linuxSystems,
  portableSystems,
  portableNcurses,
  packageSetFor,
  staticSetFor,
  goDarwin,
  ...
} @ helpers: {
  micro = import ./text/micro.nix helpers;
  ox = import ./text/ox.nix helpers;
  vim = import ./text/vim.nix helpers;

  sqlite3 = mkNixpkgsBinary {
    name = "sqlite3";
    synopsis = "Query and modify SQLite databases";
    systems = portableSystems;
    packageFor = system: pkgs:
      (staticSetFor system pkgs).sqlite.overrideAttrs {
        version = "3.55.0";
        src = buildPkgs.fetchurl {
          url = "https://sqlite.org/2026/sqlite-src-3550000.zip";
          hash = "sha256-JTKYszC7XHgDXbMzRhC3qtPwP5L2B5pmerItWOPJGo8=";
        };
        docsrc = buildPkgs.fetchurl {
          url = "https://sqlite.org/2026/sqlite-doc-3550000.zip";
          hash = "sha256-9FwzSyqjdXdpQg1qAUTNysuEo9MK/PsRsR/0TGqHuFg=";
        };
        # The fts3 test fix and shell hardening backports are in 3.55.0.
        patches = [];
      };
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = ["libz.dylib"];
  };

  less = mkNixpkgsBinary {
    name = "less";
    synopsis = "Page through files and command output";
    systems = linuxSystems;
    packageFor = system: pkgs: let
      packageSet = staticSetFor system pkgs;
    in
      (packageSet.less.override {
        ncurses = portableNcurses packageSet;
      }).overrideAttrs {
        outputs = ["out"];
        # Compile host paths instead of /nix/store ones. Globbing uses glob(3),
        # so the unshipped lessecho helper is never needed.
        buildFlags = [
          "bindir=/usr/bin"
          "libexecdir=/usr/libexec"
        ];
      };
  };

  difft = mkNixpkgsBinary {
    name = "difft";
    synopsis = "Compare files with syntax-aware structural diffs";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    darwinSystemLibraries = ["libiconv.2.dylib"];
    packageFor = target: targetPkgs:
      (packageSetFor target targetPkgs).difftastic.overrideAttrs (final: old: {
        version = "0.72.0";
        src = buildPkgs.fetchFromGitHub {
          owner = "wilfred";
          repo = "difftastic";
          tag = final.version;
          hash = "sha256-3soIU2TmHlUDVznmDm77iK+io8QZnhQ9/BkH71x89io=";
        };
        cargoHash = "sha256-KRgJ+9Sjm3elkXS+lkW6NeKyymp/3crpsuBNEQKnkvY=";
        patches =
          (old.patches or [])
          ++ buildPkgs.lib.optional (target == "aarch64-darwin") ../patches/difftastic-no-jemalloc-darwin.patch;
      });
  };

  ast-grep = mkNixpkgsBinary {
    name = "ast-grep";
    synopsis = "Search, lint, and rewrite source code by syntax";
    systems = portableSystems;
    darwinSystemLibraries = ["libiconv.2.dylib"];
    packageFor = target: pkgs: let
      packageSet =
        if target == "x86_64-linux"
        then staticSetFor target pkgs
        else packageSetFor target pkgs;
    in
      packageSet.ast-grep.overrideAttrs (final: old: {
        version = "0.51.4";
        src = buildPkgs.fetchFromGitHub {
          owner = "ast-grep";
          repo = "ast-grep";
          tag = final.version;
          hash = "sha256-e633y2CVjNMq7yBt9XsLiLMc+CS3Q0pKUDqE/5sW/SM=";
        };
        cargoHash = "sha256-O97jE3GbRtG6tLRp1TAn+mc3KFfGsYu1C5l93iUPrOI=";
        # Static musl cannot run the package's dynamic-language test suite.
        doCheck = target != "x86_64-linux" && old.doCheck;
      });
  };

  jq = mkNixpkgsBinary {
    name = "jq";
    synopsis = "Process and transform JSON data";
    systems = portableSystems;
    rewriteBuildConfigurationPaths = true;
    packageFor = system: pkgs: (staticSetFor system pkgs).jq;
  };

  yq = mkNixpkgsBinary {
    name = "yq";
    synopsis = "Process and transform YAML, JSON, and XML data";
    systems = portableSystems;
    packageFor = system: pkgs:
      (
        if system == "aarch64-darwin"
        then
          goDarwin {
            package = "yq-go";
            binary = "yq";
            subPackage = ".";
          }
        else (packageSetFor system pkgs).yq-go
      ).overrideAttrs (final: old: {
        version = "4.55.1";
        src = buildPkgs.fetchFromGitHub {
          owner = "mikefarah";
          repo = "yq";
          tag = "v${final.version}";
          hash = "sha256-3pHISA4M120wj3g5X2CLcX2xv2ZLPDSV1aRIXmaIkBw=";
        };
        vendorHash = "sha256-EVdj3BdTJLXZHFvqYJEI1yJ1my+wTk1qq7n49RjQam4=";
        patches = (old.patches or []) ++ [../patches/yq-json-error-test.patch];
        env = (old.env or {}) // {CGO_ENABLED = 0;};
        nativeBuildInputs = builtins.filter (input: input != buildPkgs.pandoc && input != buildPkgs.installShellFiles) (old.nativeBuildInputs or []);
        postInstall = "";
      });
  };
}
