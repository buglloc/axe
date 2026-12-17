{
  mkNixpkgsBinary,
  buildPkgs,
  portableSystems,
  packageSetFor,
  targetStrip,
  ...
}:
mkNixpkgsBinary {
  name = "ox";
  synopsis = "Edit text in the terminal with Lua configuration and plugins";
  systems = portableSystems;
  rewriteBuildConfigurationPaths = true;
  darwinSystemLibraries = ["libiconv.2.dylib"];
  packageFor = system: pkgs: let
    packageSet = packageSetFor system pkgs;
    ox = packageSet.ox.overrideAttrs (final: _: {
      version = "0.8.0";
      src = buildPkgs.fetchFromGitHub {
        owner = "curlpipe";
        repo = "ox";
        tag = final.version;
        hash = "sha256-qVFEQ8t6zbhZySVqgQLFk/9LRB9R21YJESC3N4QBybg=";
      };
      cargoHash = "sha256-0t6Dqu1MctwtFEh2YCxS5cIFsyCheKu/zjVxMSPZ7wQ=";
    });
  in
    if system == "aarch64-darwin"
    then ox
    else
      ox.overrideAttrs (old: {
        env =
          (old.env or {})
          // {
            RUSTFLAGS = (old.env.RUSTFLAGS or "") + " -C relocation-model=static";
          };
        postInstall =
          (old.postInstall or "")
          + ''
            ${targetStrip packageSet} -s "$out/bin/ox"
          '';
        doInstallCheck = false;
        postConfigure =
          (old.postConfigure or "")
          + ''
            patch -p1 < ${../../patches/ox-axe-defaults.patch}
          '';
        nativeInstallCheckInputs = [];
      });
}
