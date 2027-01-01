# Giấy phép và notice của phần mềm bên thứ ba

`ninevox.exe` và `ninevox-beatrice.exe` chứa mã của các thư viện dưới đây. **Khi đưa chúng cho người khác, phải gửi kèm
file này và `THIRD-PARTY-LICENSES.txt`.** File đó có văn bản giấy phép đầy đủ của mọi thư viện trong bảng cuối trang. Các đường dẫn `vendor\<tên>\` dưới đây là
mã nguồn của thư viện sau khi chạy `cargo vendor vendor`; thư mục này không nằm trong kho mã.

## Khử noise: nnnoiseless 0.5.2 (RNNoise)

- Nguồn: <https://github.com/jneem/nnnoiseless>, bản chuyển sang Rust của
  [RNNoise](https://github.com/xiph/rnnoise) (Xiph.Org), gồm cả model đã huấn luyện sẵn.
- Vị trí: `vendor\nnnoiseless`. Giấy phép: BSD-3-Clause.

```text
Copyright (c) 2020, Joe Neeman
Copyright (c) 2017, Mozilla
Copyright (c) 2007-2017, Jean-Marc Valin
Copyright (c) 2005-2017, Xiph.Org Foundation
Copyright (c) 2003-2004, Mark Borgerding

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of the Xiph.Org Foundation nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Thư viện đi kèm nnnoiseless

NineVox dùng các thư viện này theo giấy phép MIT.

| Thư viện | Phiên bản | Giấy phép khai báo | Bản quyền |
|---|---|---|---|
| easyfft | 0.4.2 | MIT OR Apache-2.0 | Copyright (c) 2015 The RustFFT Developers |
| generic_singleton | 0.5.3 | MIT OR Apache-2.0 | Copyright (c) 2015 The RustFFT Developers |
| anymap3 | 1.1.0 | BlueOak-1.0.0 OR MIT OR Apache-2.0 | Copyright (c) 2014–2022 Chris Morgan |
| array-init | 2.1.0 | MIT OR Apache-2.0 | Copyright (c) 2017-2020 The array-init developers |
| realfft | 3.5.1 | MIT | Copyright (c) 2020 Henrik Enquist and RealFFT contributors |
| rustfft | 6.4.1 | MIT OR Apache-2.0 | Copyright (c) 2015 The RustFFT Developers |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| primal-check | 0.3.4 | MIT OR Apache-2.0 | Copyright (c) 2014 Huon Wilson |
| strength_reduce | 0.2.4 | MIT OR Apache-2.0 | Copyright (c) 2015 The RustFFT Developers |
| transpose | 0.2.3 | MIT OR Apache-2.0 | Copyright (c) 2022 The transpose Developers |

```text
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

## Giao diện VST3

`ninevox-beatrice.exe` nói chuyện với plugin qua giao diện VST3 công khai. `src/ai/vst3.rs` tự khai báo lại phần giao diện cần dùng (mã số, thứ tự hàm, cấu trúc) theo
header công khai của Steinberg tại <https://github.com/steinbergmedia/vst3_pluginterfaces>; không có mã nguồn hay thư viện nào của VST SDK trong bản build.
VST là nhãn hiệu của Steinberg Media Technologies GmbH.

```text
MIT License

Copyright (c) 2026, Steinberg Media Technologies GmbH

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

## Toàn bộ thư viện trong bản build Windows

Bản 0.2.1 chuyển phần vẽ cửa sổ từ OpenGL sang DirectX 12: bỏ `glow`, `glutin` và các crate đi kèm, thêm
`wgpu` 30.0.2, `naga`, `egui-wgpu`, `gpu-allocator` và các crate đi kèm. `codespan-reporting` 0.13.1 chỉ có
giấy phép Apache-2.0 (văn bản ở `vendor\codespan-reporting\LICENSE`); các thư viện mới còn lại đều dùng được
theo MIT. Trình biên dịch shader `d3dcompiler_47.dll` là của Windows, không đi kèm app.

Bản 0.2 không thêm thư viện nào vào danh sách. `raw-window-handle` 0.6.2 nay được dùng trực tiếp, và `png`
0.18.1 được dùng thêm cho công cụ chụp giao diện; cả hai đã có sẵn từ bản trước. Font Segoe UI được đọc từ
Windows lúc chạy, không đi kèm app.

Lấy từ `cargo tree -e normal --target x86_64-pc-windows-msvc`. Danh sách gồm cả thư viện chỉ chạy lúc
biên dịch (ví dụ `syn`, `quote`). Font mặc định của egui (`epaint_default_fonts`) theo OFL-1.1 và Ubuntu
Font Licence; văn bản nằm trong `vendor\epaint_default_fonts\fonts`.

| Thư viện | Giấy phép | Nguồn |
|---|---|---|
| accesskit 0.25.2 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| adler2 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| ahash 0.8.17 | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash |
| allocator-api2 0.2.22 | MIT OR Apache-2.0 | https://github.com/zakarumych/allocator-api2 |
| anymap3 1.1.0 | BlueOak-1.0.0 OR MIT OR Apache-2.0 | https://github.com/reivilibre/anymap3 |
| array-init 2.1.0 | MIT OR Apache-2.0 | https://github.com/Manishearth/array-init/ |
| arrayvec 0.7.9 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| bit-set 0.10.0 | Apache-2.0 OR MIT | https://github.com/contain-rs/bit-set |
| bit-vec 0.9.1 | Apache-2.0 OR MIT | https://github.com/contain-rs/bit-vec |
| bitflags 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| bytemuck 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| bytemuck_derive 1.12.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| byteorder-lite 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite |
| cfg-if 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| codespan-reporting 0.13.1 | Apache-2.0 | https://github.com/brendanzab/codespan |
| color 0.3.3 | Apache-2.0 OR MIT | https://github.com/linebender/color |
| crc32fast 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| cursor-icon 1.2.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/cursor-icon |
| document-features 0.2.12 | MIT OR Apache-2.0 | https://github.com/slint-ui/document-features |
| dpi 0.1.2 | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit |
| easyfft 0.4.2 | MIT OR Apache-2.0 | https://github.com/WalterSmuts/easyfft |
| ecolor 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| eframe 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/eframe |
| egui 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| egui-wgpu 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui-wgpu |
| egui-winit 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/egui-winit |
| either 1.19.0 | MIT OR Apache-2.0 | https://github.com/rayon-rs/either |
| emath 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/emath |
| epaint 0.38.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/epaint |
| epaint_default_fonts 0.38.1 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts |
| equivalent 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| euclid 0.22.14 | MIT OR Apache-2.0 | https://github.com/servo/euclid |
| fdeflate 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate |
| fearless_simd 1.4.0 | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| fearless_simd_macros 0.1.0 | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| flate2 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| foldhash 0.2.0 | Zlib | https://github.com/orlp/foldhash |
| font-types 0.12.7 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| generic_singleton 0.5.3 | MIT OR Apache-2.0 | https://github.com/WalterSmuts/generic_singleton |
| gpu-allocator 0.28.0 | MIT OR Apache-2.0 | https://github.com/Traverse-Research/gpu-allocator |
| guillotiere 0.7.0 | MIT/Apache-2.0 | https://github.com/nical/guillotiere |
| half 2.7.1 | MIT OR Apache-2.0 | https://github.com/VoidStarKat/half-rs |
| harfrust 0.15.0 | MIT | https://github.com/harfbuzz/harfrust |
| hashbrown 0.16.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashbrown 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hound 3.5.1 | Apache-2.0 | https://github.com/ruuda/hound |
| image 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image |
| indexmap 2.15.0 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| itertools 0.15.0 | MIT OR Apache-2.0 | https://github.com/rust-itertools/itertools |
| itoa 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| kurbo 0.13.2 | Apache-2.0 OR MIT | https://github.com/linebender/kurbo |
| libloading 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ |
| libm 0.2.16 | MIT | https://github.com/rust-lang/compiler-builtins |
| linebender_resource_handle 0.1.1 | Apache-2.0 OR MIT | https://github.com/linebender/raw_resource_handle |
| litrs 1.1.0 | MIT OR Apache-2.0 | https://github.com/LukasKalbertodt/litrs |
| lock_api 0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| log 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| memchr 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| miniz_oxide 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| moxcms 0.8.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git |
| naga 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| naga-types 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| nnnoiseless 0.5.2 | BSD-3-Clause | https://github.com/jneem/nnnoiseless |
| nohash-hasher 0.2.0 | Apache-2.0 OR MIT | https://github.com/paritytech/nohash-hasher |
| num-complex 0.4.6 | MIT OR Apache-2.0 | https://github.com/rust-num/num-complex |
| num-integer 0.1.47 | MIT OR Apache-2.0 | https://github.com/rust-num/num-integer |
| num-traits 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| once_cell 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| ordered-float 5.5.1 | MIT | https://github.com/reem/rust-ordered-float |
| parking_lot 0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| parking_lot_core 0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| peniko 0.6.1 | Apache-2.0 OR MIT | https://github.com/linebender/peniko |
| pin-project-lite 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| png 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| pollster 1.0.3 | MIT OR Apache-2.0 | https://github.com/zesterer/pollster |
| polycool 0.4.0 | MIT OR Apache-2.0 | https://github.com/linebender/kurbo |
| presser 0.3.1 | MIT OR Apache-2.0 | https://github.com/EmbarkStudios/presser |
| primal-check 0.3.4 | MIT OR Apache-2.0 | https://github.com/huonw/primal |
| proc-macro2 1.0.112 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| profiling 1.0.18 | MIT OR Apache-2.0 | https://github.com/aclysma/profiling |
| pxfm 0.2.4 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm |
| quote 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| range-alloc 0.1.5 | MIT OR Apache-2.0 | https://github.com/gfx-rs/range-alloc |
| raw-window-handle 0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |
| read-fonts 0.46.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| realfft 3.5.1 | MIT | https://github.com/HEnquist/realfft |
| renderdoc-sys 1.1.0 | MIT OR Apache-2.0 | https://github.com/ebkalderon/renderdoc-rs |
| rustc-hash 1.1.0 | Apache-2.0 OR MIT | https://github.com/rust-lang-nursery/rustc-hash |
| rustc-hash 2.1.5 | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash |
| rustfft 6.4.1 | MIT OR Apache-2.0 | https://github.com/ejmahler/RustFFT |
| scopeguard 1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| self_cell 1.3.0 | Apache-2.0 OR GPL-2.0-only | https://github.com/Voultapher/self_cell |
| serde 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| simd-adler32 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| skrifa 0.49.0 | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| smallvec 1.16.7 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| smol_str 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/smol_str |
| stable_deref_trait 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| static_assertions 1.1.0 | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs |
| strength_reduce 0.2.4 | MIT OR Apache-2.0 | http://github.com/ejmahler/strength_reduce |
| syn 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| synstructure 0.14.0 | MIT | https://github.com/mystor/synstructure |
| thiserror 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl 2.0.24 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| tracing 0.1.45 | MIT | https://github.com/tokio-rs/tracing |
| tracing-core 0.1.37 | MIT | https://github.com/tokio-rs/tracing |
| transpose 0.2.3 | MIT OR Apache-2.0 | https://github.com/ejmahler/transpose |
| type-map 0.5.1 | MIT OR Apache-2.0 | https://github.com/kardeiz/type-map |
| unicode-general-category 1.1.0 | Apache-2.0 | https://github.com/yeslogic/unicode-general-category |
| unicode-ident 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| unicode-properties 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-properties |
| unicode-segmentation 1.14.0 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| unicode-width 0.2.3 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| uuid 1.30.0 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| vello_common 0.4.0 | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| vello_cpu 0.4.0 | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| wasapi 0.28.0 | MIT | https://github.com/HEnquist/wasapi-rs |
| web-time 1.1.0 | MIT OR Apache-2.0 | https://github.com/daxpedda/web-time |
| wgpu 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| wgpu-core 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| wgpu-core-deps-windows-linux-android 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| wgpu-hal 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| wgpu-naga-bridge 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| wgpu-types 30.0.2 | MIT OR Apache-2.0 | https://github.com/gfx-rs/wgpu |
| windows 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-collections 0.3.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-core 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-future 0.3.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-implement 0.60.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-interface 0.59.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-numerics 0.3.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-result 0.4.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-strings 0.5.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys 0.52.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-targets 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-threading 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| winit 0.30.13 | Apache-2.0 | https://github.com/rust-windowing/winit |
| yoke 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| yoke-derive 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerocopy 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| zerocopy-derive 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| zerofrom 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerofrom-derive 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zmij 1.0.23 | MIT | https://github.com/dtolnay/zmij |
