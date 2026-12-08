{
  buildPkgs,
  libpcapMinimal,
  targetStrip,
  ...
}: staticSet:
(staticSet.wireshark-cli.override {
  asciidoctor = null;
  makeWrapper = null;
  withExtras = false;
}).overrideAttrs (final: old: {
  version = "5.0.0";
  src = buildPkgs.fetchurl {
    url = "https://www.wireshark.org/download/src/wireshark-${final.version}.tar.xz";
    hash = "sha256-WdiWvkBtdfHS5D1GH5gE/8umIYJCqKH9S7LP2j8eK4o=";
  };
  patches = [../../patches/wireshark-dumpcap-path.patch];
  outputs = ["out"];
  buildInputs = [
    staticSet.c-ares
    staticSet.glib
    staticSet.libgcrypt
    staticSet.libgpg-error
    (libpcapMinimal staticSet)
    staticSet.libxml2
    staticSet.pcre2
    staticSet.zlib-ng
  ];
  propagatedBuildInputs = [];
  cmakeFlags =
    [
      "-DCMAKE_INSTALL_LIBDIR=lib"
      "-DLEMON_C_COMPILER=cc"
      "-DBUILD_SHARED_LIBS=OFF"
      "-DUSE_STATIC=ON"
      "-DENABLE_PLUGINS=OFF"
      "-DENABLE_SOFTWARE_UPDATE=OFF"
      "-DBUILD_wireshark=OFF"
      "-DBUILD_stratoshark=OFF"
      "-DBUILD_strato=OFF"
      "-DBUILD_tshark=ON"
      "-DBUILD_dumpcap=ON"
      "-DENABLE_PCAP=ON"
      "-DBUILD_tfshark=OFF"
      "-DBUILD_rawshark=OFF"
      "-DBUILD_text2pcap=OFF"
      "-DBUILD_mergecap=OFF"
      "-DBUILD_reordercap=OFF"
      "-DBUILD_editcap=OFF"
      "-DBUILD_capinfos=OFF"
      "-DBUILD_captype=OFF"
      "-DBUILD_randpkt=OFF"
      "-DBUILD_dftest=OFF"
      "-DBUILD_dcerpcidl2wrs=OFF"
      "-DBUILD_androiddump=OFF"
      "-DBUILD_sshdump=OFF"
      "-DBUILD_ciscodump=OFF"
      "-DBUILD_dpauxmon=OFF"
      "-DBUILD_randpktdump=OFF"
      "-DBUILD_wifidump=OFF"
      "-DBUILD_sdjournal=OFF"
      "-DBUILD_udpdump=OFF"
      "-DBUILD_sharkd=OFF"
      "-DBUILD_mmdbresolve=OFF"
      "-DENABLE_ZLIB=OFF"
      "-DENABLE_ZLIBNG=ON"
      "-DENABLE_XXHASH=OFF"
      "-DENABLE_MINIZIP=OFF"
      "-DENABLE_MINIZIPNG=OFF"
      "-DENABLE_LZ4=OFF"
      "-DENABLE_BROTLI=OFF"
      "-DENABLE_SNAPPY=OFF"
      "-DENABLE_ZSTD=OFF"
      "-DENABLE_NGHTTP2=OFF"
      "-DENABLE_NGHTTP3=OFF"
      "-DENABLE_LUA=OFF"
      "-DENABLE_SMI=OFF"
      "-DENABLE_GNUTLS=OFF"
      "-DENABLE_PKCS11=OFF"
      "-DENABLE_CAP=OFF"
      "-DENABLE_NETLINK=OFF"
      "-DENABLE_KERBEROS=OFF"
      "-DENABLE_SBC=OFF"
      "-DENABLE_SPANDSP=OFF"
      "-DENABLE_BCG729=OFF"
      "-DENABLE_AMRNB=OFF"
      "-DENABLE_AMRWB=OFF"
      "-DENABLE_ILBC=OFF"
      "-DENABLE_OPUS=OFF"
      "-DENABLE_SINSP=OFF"
      "-DENABLE_CPUINFO=OFF"
    ]
    ++ staticSet.lib.optionals (staticSet.stdenv.buildPlatform != staticSet.stdenv.hostPlatform) [
      "-DHAVE_C99_VSNPRINTF_EXITCODE__TRYRUN_OUTPUT="
      "-DHAVE_C99_VSNPRINTF_EXITCODE=0"
    ];
  postConfigure =
    (old.postConfigure or "")
    + ''
      sed -i 's/;/" "/g' CMakeFiles/{tshark,dumpcap}.dir/link.txt
    '';
  buildPhase = ''
    runHook preBuild
    cmake --build . --parallel "$NIX_BUILD_CORES" --target tshark dumpcap
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm755 run/tshark "$out/bin/tshark"
    install -Dm755 run/dumpcap "$out/bin/dumpcap"
    ${targetStrip staticSet} -s "$out/bin/tshark" "$out/bin/dumpcap"
    runHook postInstall
  '';
  postInstall = "";
  postFixup = "";
})
