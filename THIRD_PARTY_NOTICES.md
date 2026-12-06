# Third-Party Notices

AM Light is licensed under the **MIT License** (see [LICENSE](LICENSE)).

The following permissive open-source projects and assets are acknowledged for design/endpoint reference, inspiration, or bundled font distribution. All backend and UI implementations in AM Light are written natively in pure Rust.

---

## 1. CirrusMusic

- **Repository**: <https://github.com/Guang233/CirrusMusic>
- **License**: MIT License
- **Usage**: Referenced for NetEase Cloud Music recommendation, listening history, and endpoint flow design in AM Light's pure-Rust NetEase backend (`src/netease_api.rs`). No C++/Qt code or LGPL/Apache third-party assets from CirrusMusic are included in AM Light.

```text
MIT License

Copyright (c) 2026 guang233

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 2. NeteaseCloudMusicApiEnhanced (`api-enhanced`)

- **Repository**: <https://github.com/NeteaseCloudMusicApiEnhanced/api-enhanced>
- **License**: MIT License
- **Usage**: Referenced for public NetEase Cloud Music HTTP/EAPI endpoint parameter schemas.

```text
MIT License

Copyright (c) 2013-2022 Binaryify

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 3. BBPlayer

- **Repository**: <https://github.com/bbplayer-app/bbplayer>
- **License**: MIT License
- **Usage**: Referenced for Bilibili audio/music recommendation, watch history, collection/series, and CDN selection patterns in AM Light's pure-Rust Bilibili backend (`src/bilibili_api.rs`).

```text
MIT License

Copyright (c) 2025 Roitium.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 4. Inter Variable Font

- **Repository**: <https://github.com/rsms/inter>
- **License**: SIL Open Font License, Version 1.1
- **Copyright**: `Copyright (c) 2016 The Inter Project Authors`
- **Full License Text**: Bundled at [assets/fonts/OFL.txt](assets/fonts/OFL.txt).

---

## Clean-Room Statement

AM Light's Spotify and QQ Music backends are independent clean-room pure-Rust implementations built solely against observed public platform HTTP/wire protocols. No source code, scripts, parsers, or binary assets from any copyleft (GPL/AGPL/LGPL) or proprietary project are incorporated into AM Light.


---

## 5. Auralis source-plugin runtime and integrity dependencies

The following entries apply to the native third-party source-plugin system added
to Auralis. They supplement the original notices above without changing their
wording or the project LICENSE. Unlike the existing native Rust UI and music
backends, this isolated JavaScript worker links the C-based QuickJS-NG engine
through the rquickjs bindings. Third-party music scripts are user-provided and
are not relicensed or bundled by this dependency notice.

### rquickjs and QuickJS-NG

- Rust bindings: rquickjs, rquickjs-core and rquickjs-sys **0.15.0**, MIT.
- rquickjs copyright: Copyright (c) 2020 Mees Delzenne; Copyright (c) 2025 Rquickjs Contributors.
- Binding repository: <https://github.com/DelSkayn/rquickjs>.
- Embedded engine: QuickJS-NG **0.18.0**, identified from the actual packaged quickjs.h version macros.
- Engine repository: <https://github.com/quickjs-ng/quickjs>.
- Engine license: [MIT license and engine copyright notices](docs/licenses/source-plugins/quickjs-ng-0.18.0-LICENSE.txt).
- Additional engine source copyright and permission notices, including the C atomics
  definitions by Marcin Kolny, are retained in
  [QuickJS source notices](docs/licenses/source-plugins/quickjs-ng-0.18.0-SOURCE-NOTICES.txt).
- The compiled Unicode tables include Unicode data, Copyright (c) 1991-2026 Unicode, Inc.,
  licensed under [Unicode License V3](docs/licenses/source-plugins/quickjs-ng-0.18.0-UNICODE-LICENSE-V3.txt).

### SHA-256 and additional locked dependencies

sha2 **0.10.9** is provided by the RustCrypto Developers under MIT OR Apache-2.0.
Auralis uses it for source revision/integrity digests and cache identifiers. Its
original license files retain the copyright notices for Graydon Hoare, Mozilla
Foundation and Artyom Pavlov. Repository: <https://github.com/RustCrypto/hashes>.

The table lists all newly introduced registry packages in this feature's Cargo.lock
diff. License files are copied from the exact local Cargo registry packages used
for this build. Where a component offers MIT OR Apache-2.0, both supplied texts
are retained. Build-only dependencies are included for completeness.

| Component | Locked version | License declaration | Original license text |
| --- | --- | --- | --- |
| allocator-api2 | 0.2.22 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/allocator-api2-0.2.22-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/allocator-api2-0.2.22-LICENSE-MIT.txt) |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/block-buffer-0.10.4-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/block-buffer-0.10.4-LICENSE-MIT.txt) |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/cpufeatures-0.2.17-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/cpufeatures-0.2.17-LICENSE-MIT.txt) |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/crypto-common-0.1.7-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/crypto-common-0.1.7-LICENSE-MIT.txt) |
| digest | 0.10.7 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/digest-0.10.7-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/digest-0.10.7-LICENSE-MIT.txt) |
| foldhash | 0.2.0 | Zlib | [LICENSE](docs/licenses/source-plugins/foldhash-0.2.0-LICENSE.txt) |
| generic-array | 0.14.7 | MIT | [LICENSE](docs/licenses/source-plugins/generic-array-0.14.7-LICENSE.txt) |
| relative-path | 2.0.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/relative-path-2.0.4-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/relative-path-2.0.4-LICENSE-MIT.txt) |
| rquickjs | 0.15.0 | MIT | [LICENSE](docs/licenses/source-plugins/rquickjs-0.15.0-LICENSE.txt) |
| rquickjs-core | 0.15.0 | MIT | [shared rquickjs MIT license](docs/licenses/source-plugins/rquickjs-0.15.0-LICENSE.txt) |
| rquickjs-sys | 0.15.0 | MIT | [shared rquickjs MIT license](docs/licenses/source-plugins/rquickjs-0.15.0-LICENSE.txt) |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/sha2-0.10.9-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/sha2-0.10.9-LICENSE-MIT.txt) |
| typenum | 1.20.1 | MIT OR Apache-2.0 | [LICENSE](docs/licenses/source-plugins/typenum-1.20.1-LICENSE.txt), [LICENSE-APACHE](docs/licenses/source-plugins/typenum-1.20.1-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/typenum-1.20.1-LICENSE-MIT.txt) |
| version_check | 0.9.5 | MIT/Apache-2.0 | [LICENSE-APACHE](docs/licenses/source-plugins/version_check-0.9.5-LICENSE-APACHE.txt), [LICENSE-MIT](docs/licenses/source-plugins/version_check-0.9.5-LICENSE-MIT.txt) |
