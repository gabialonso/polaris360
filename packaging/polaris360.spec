# Packs the binaries of `cargo build --release`. From the root of the repository:
#   rpmbuild -bb packaging/polaris360.spec --define "root $PWD" --define "_rpmdir $PWD/target/rpm"
%global debug_package %{nil}

Name:           polaris360
Version:        0.3.2
Release:        1%{?dist}
Summary:        Prepare your Xbox 360 games for Aurora
License:        GPL-3.0-only AND MIT AND OFL-1.1
URL:            https://github.com/gabialonso/polaris360

Requires:       aria2 7zip unar udisks2 util-linux xdg-utils
# Loaded at run time, so rpm cannot see them.
Requires:       libglvnd-egl libwayland-client libxkbcommon
Recommends:     xdg-desktop-portal

%description
Paste the links of your own games: Polaris360 downloads and extracts them,
identifies each game, converts ISO images and copies everything to a FAT32
USB drive, checking every file.

%install
cd %{root}
install -Dpm755 -t %{buildroot}%{_bindir} target/release/polaris360 target/release/polaris
install -Dpm644 -t %{buildroot}%{_datadir}/applications packaging/io.github.gabialonso.polaris360.desktop
install -Dpm644 -t %{buildroot}%{_metainfodir} packaging/io.github.gabialonso.polaris360.metainfo.xml
install -Dpm644 docs/brand/icon.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.gabialonso.polaris360.svg
install -Dpm644 docs/brand/icon-256.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/io.github.gabialonso.polaris360.png
install -Dpm644 -t %{buildroot}%{_licensedir}/%{name} LICENSE crates/xbox/LICENSE-iso2god
install -Dpm644 assets/fonts/selawik/LICENSE* %{buildroot}%{_licensedir}/%{name}/LICENSE-selawik

%files
%license %{_licensedir}/%{name}
%{_bindir}/polaris360
%{_bindir}/polaris
%{_datadir}/applications/io.github.gabialonso.polaris360.desktop
%{_metainfodir}/io.github.gabialonso.polaris360.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/io.github.gabialonso.polaris360.*
