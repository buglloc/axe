{
  mkNixpkgsPackage,
  buildPkgs,
  ...
}: let
  pythonVersion = "3.14";
  version = "3.14.11-web.1";

  pythonSources = {
    aarch64-linux = {
      url = "https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.14.11%2B20261215-aarch64-unknown-linux-musl-lto%2Bstatic-full.tar.zst";
      hash = "sha256-P8n5iO8H0cBX6t2icdyOtLei0IWzRu9PJ7wFF04j0+s=";
    };
    aarch64-darwin = {
      url = "https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.14.11%2B20261215-aarch64-apple-darwin-pgo%2Blto-full.tar.zst";
      hash = "sha256-OmlBvux39trlFjtRRJjz6AJVfpoZwRR9XIZUoyfHwnM=";
    };
    x86_64-linux = {
      url = "https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.14.11%2B20261215-x86_64-unknown-linux-musl-lto%2Bstatic-full.tar.zst";
      hash = "sha256-TZ9o0RMONKwLHOS4IU+W1xrQHeFw0iEb3wsQn9iSbYA=";
    };
  };

  wheelSources = [
    {
      name = "anyio-4.16.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/a9/16/7757fb84c819accc7d7e9af5291b261e4abb8627ee040f99e7d35ef2457a/anyio-4.16.0-py3-none-any.whl";
      hash = "sha256-xmrmNOC4IoOWuAF0G+sylDJtS2EC97ukBBwN+1jCkCY=";
    }
    {
      name = "beautifulsoup4-4.15.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/88/c6/92fcd42f1ba33e1184263f25bfabf3d27c383410470f169e4b8163bf9c17/beautifulsoup4-4.15.0-py3-none-any.whl";
      hash = "sha256-1viN5i4dTjjssQd+uXJM0O/ynSoIyhakAem56T8RfPk=";
    }
    {
      name = "certifi-2026.11.20-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/6d/39/5eec3296860b94ac20bb8ed807725b88f6adfab3f343df592afd975f5f86/certifi-2026.11.20-py3-none-any.whl";
      hash = "sha256-dCLfJSQ3Z7mHcDGiJIyxTQndrJvu6Eb0zvPVyRkdSI8=";
    }
    {
      name = "charset_normalizer-3.5.3-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/d2/0d/07ab8eb9b7015274353eac2add4067bde1ab1b51912bbae505392905eedd/charset_normalizer-3.5.3-py3-none-any.whl";
      hash = "sha256-luJosMvaAWrFGVEylPzRcDImQIW2AKuqxYuTBJR34TI=";
    }
    {
      name = "distro-1.9.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/12/b3/231ffd4ab1fc9d679809f356cebee130ac7daa00d6d6f3206dd4fd137e9e/distro-1.9.0-py3-none-any.whl";
      hash = "sha256-e//ZJdZRaPhQJ9jamva92rZYE1uEBnCiI1ibwMjvArI=";
    }
    {
      name = "h11-0.16.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/04/4b/29cac41a4d98d144bf5f6d33995617b185d14b22401f75ca86f384e87ff1/h11-0.16.0-py3-none-any.whl";
      hash = "sha256-Y8+LvnUi3jv2WTL9odnCdyBk/7Pa5i1Vky2lSzHLbIY=";
    }
    {
      name = "httpcore-1.0.9-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/7e/f5/f66802a942d491edb555dd61e3a9961140fd64c90bce1eafd741609d334d/httpcore-1.0.9-py3-none-any.whl";
      hash = "sha256-LUAHRqQGaPyd7JgQI5BytAtEhLZAqMOP1lSgJMehv1U=";
    }
    {
      name = "httpx-0.29.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/82/c6/dddba524648da23345e446e6413530474e19e44122dba752d34ae7c4ae57/httpx-0.29.0-py3-none-any.whl";
      hash = "sha256-ZzTc90LO1ugBjkXT+fdyiXW2s+EIWiTz4sBWBp2Fi9E=";
    }
    {
      name = "idna-3.22-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/30/a7/caf58945e4b58d65a2e1600a58874c054186ed409c4ea39de423a0862dcb/idna-3.22-py3-none-any.whl";
      hash = "sha256-MaMa8TMtcQA4NLunXWrONrXGiTKifoA9dF0/sOeJiOQ=";
    }
    {
      name = "requests-2.34.2-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/a0/f4/c67b0b3f1b9245e8d266f0f112c500d50e5b4e83cb6f3b71b6528104182a/requests-2.34.2-py3-none-any.whl";
      hash = "sha256-Kg1gwXL4OsarMeRVSQbA87NYjTe1y5ObHAYfSQfieOA=";
    }
    {
      name = "soupsieve-4.1.5-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/c5/3b/91a60d8304276888a5f4cbf0430de9d8fe68e5ac15e0721f858d368c4011/soupsieve-4.1.5-py3-none-any.whl";
      hash = "sha256-3IJsh52hml9LrFvDJtvwKXLqrp+2PaM3N/+hdhEuBz4=";
    }
    {
      name = "typing_extensions-4.16.0-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/49/d3/b8441a820a491ddfc024b0b0cf0393375b75ea13866d9c66727e54c2fc80/typing_extensions-4.16.0-py3-none-any.whl";
      hash = "sha256-SByqSBN06BPBsXatoU6X8fZ6RTnOnP6z81DXjWNwwug=";
    }
    {
      name = "urllib3-2.8.1-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/2a/6c/4df62db7d535c9b55abf7dfc92f86f15234eb82f7f45ce9ffc2be9f70743/urllib3-2.8.1-py3-none-any.whl";
      hash = "sha256-EuF6Hs9aS5LIW1DkPGJLA5Azvw/625j3fNjlP6V7BDU=";
    }
    {
      name = "websockets-17.4-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/eb/27/9db924cb0dbf22eade78d98fbae77790f9bf6bc729e6ab29aef9d68e4156/websockets-17.4-py3-none-any.whl";
      hash = "sha256-xr0sl4GRVZKyCRYNDwF9THyCrVMHXmsMJNKokpnn+ek=";
    }
    {
      name = "pyasn1-0.6.5-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/19/1f/3eefd5c84c35cae44549ce1c7f7e58f7945b34f5a6bce07a135438522073/pyasn1-0.6.5-py3-none-any.whl";
      hash = "sha256-QBew/OElCWuFc7OcmJ/bGksZz3YeaDOYGEVQ/qDmZYc=";
    }
    {
      name = "PySocks-1.7.1-py3-none-any.whl";
      url = "https://files.pythonhosted.org/packages/8d/59/b4572118e098ac8e46e399a1dd0f2d85403ce8bbaad9ec79373ed6badaf9/PySocks-1.7.1-py3-none-any.whl";
      hash = "sha256-JyW9CpklkZubUXOe6l+eK66R6DKIEIqa0ziy46RDXuU=";
    }
  ];

  wheels = map buildPkgs.fetchurl wheelSources;

  mkPythonWeb = system: let
    source = pythonSources.${system};
  in
    buildPkgs.stdenvNoCC.mkDerivation {
      pname = "python-web";
      inherit version;

      src = buildPkgs.fetchurl {
        name = "python-web-${system}.tar.zst";
        inherit (source) url hash;
      };

      dontUnpack = true;
      nativeBuildInputs = [
        buildPkgs.binutils
        buildPkgs.gnutar
        buildPkgs.unzip
        buildPkgs.zstd
      ];

      installPhase = ''
        runHook preInstall

        archive="$TMPDIR/archive"
        mkdir -p "$archive"
        tar --zstd -xf "$src" -C "$archive" \
          python/install python/licenses python/PYTHON.json
        cp -a "$archive/python/install/." "$out"
        mkdir -p "$out/share/python-build-standalone"
        cp -a "$archive/python/licenses" "$out/share/python-build-standalone/"
        cp "$archive/python/PYTHON.json" "$out/share/python-build-standalone/"
        chmod -R u+w "$out"

        site="$out/lib/python${pythonVersion}/site-packages"
        for wheel in ${toString wheels}; do
          if ! unzip -p "$wheel" '*/WHEEL' | grep -Fqx 'Root-Is-Purelib: true'; then
            echo "python-web: $wheel is not a pure Python wheel" >&2
            exit 1
          fi
          if unzip -Z1 "$wheel" | grep -Eq '\.(so|pyd|dylib)(\.|$)'; then
            echo "python-web: $wheel contains a native extension" >&2
            exit 1
          fi
          unzip -q "$wheel" -d "$site"
        done

        cat > "$site/sitecustomize.py" <<'PY'
        import os

        os.environ.setdefault(
            "SSL_CERT_FILE",
            os.path.join(os.path.dirname(__file__), "certifi", "cacert.pem"),
        )
        PY

        rm -rf \
          "$out/include" \
          "$out/lib/pkgconfig" \
          "$out/lib/libpython${pythonVersion}.a" \
          "$out/lib/libpython${pythonVersion}.dylib" \
          "$out/lib/python${pythonVersion}"/config-* \
          "$out/lib/python${pythonVersion}/ensurepip" \
          "$out/lib/python${pythonVersion}/idlelib" \
          "$out/lib/python${pythonVersion}/site-packages/pip" \
          "$out/lib/python${pythonVersion}"/site-packages/pip-*.dist-info \
          "$out/lib/python${pythonVersion}/test" \
          "$out/lib/python${pythonVersion}/tkinter" \
          "$out/lib/python${pythonVersion}/turtledemo" \
          "$out/lib/python${pythonVersion}/venv" \
          "$out/lib/itcl"* \
          "$out/lib/tcl"* \
          "$out/lib/thread"* \
          "$out/lib/tk"* \
          "$out/share/man"

        find "$out/bin" -mindepth 1 \
          ! -name python \
          ! -name python3 \
          ! -name "python${pythonVersion}" \
          -delete
        find "$site" -type d -name __pycache__ -prune -exec rm -rf {} +
        find "$site" -type f -name '*.pyc' -delete

        ${buildPkgs.lib.optionalString (buildPkgs.lib.hasSuffix "-linux" system) ''
          if readelf -l "$out/bin/python${pythonVersion}" | grep -Fq INTERP; then
            echo "python-web: interpreter has PT_INTERP" >&2
            exit 1
          fi
          if readelf -d "$out/bin/python${pythonVersion}" 2>&1 | grep -Fq NEEDED; then
            echo "python-web: interpreter has DT_NEEDED" >&2
            exit 1
          fi
        ''}
        if find "$site" -type f \( -name '*.so' -o -name '*.pyd' -o -name '*.dylib' \) -print -quit | grep -q .; then
          echo "python-web: site-packages contains a native extension" >&2
          exit 1
        fi
        if grep -R -a -Fq /nix/store/ "$out"; then
          echo "python-web: packaged tree contains a /nix/store reference" >&2
          exit 1
        fi

        runHook postInstall
      '';
    };
in {
  python = mkNixpkgsPackage {
    name = "python";
    aliases = ["python3"];
    synopsis = "Static Python with HTTP, WebSocket, and HTML libraries";
    systems = builtins.attrNames pythonSources;
    packageFor = system: _: mkPythonWeb system;
    entrypoint = "bin/python3.14";
  };
}
