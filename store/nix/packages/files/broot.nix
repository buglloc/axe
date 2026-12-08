{
  mkNixpkgsBinary,
  buildPkgs,
  linuxSystems,
  staticSetFor,
  ...
}:
mkNixpkgsBinary {
  name = "broot";
  synopsis = "Browse directory trees with fuzzy search and file previews";
  systems = linuxSystems;
  packageFor = system: pkgs:
    (staticSetFor system pkgs).broot.overrideAttrs (final: old: {
      version = "1.62.0";
      src = buildPkgs.fetchFromGitHub {
        owner = "Canop";
        repo = "broot";
        tag = "v${final.version}";
        hash = "sha256-UbFmxPzhkK0DnaOxdvFBlPGL255ikAR/HnMcebUQ63M=";
      };
      cargoHash = "sha256-3G23F4dqf0zwTiBqWoEVoVCaT4YjidY0P+of+lcyAhk=";
      patches =
        (old.patches or [])
        ++ [
          ../../patches/broot-disable-shell-install-prompt.patch
          ../../patches/broot-read-only-startup.patch
        ];
      buildInputs = [];
      env = builtins.removeAttrs (old.env or {}) ["RUSTONIG_SYSTEM_LIBONIG"];
      postPatch = ''
        substituteInPlace Cargo.toml \
          --replace-fail 'build = "build.rs"' 'build = false'
      '';
      preCheck =
        (old.preCheck or "")
        + ''
          export HOME="$TMPDIR/broot-home"
          mkdir -p "$HOME"
        '';
      postInstall = "";
      doInstallCheck = false;
      nativeInstallCheckInputs = [];
    });
}
