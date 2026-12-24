# Bộ hóa đơn mẫu để test Fakt-utils Rust

1916 file: 1015 file tự tạo và 901 file lấy từ các bộ mẫu công khai. Ngày chốt bộ luật: 24/12/2026.

## Chạy nhanh

Cần Node 20 trở lên. Giải nén ở đường dẫn ngắn, ví dụ `C:\test\`, vì tên file dài. Build app như anh vẫn làm rồi chạy:

```
node tools\run.mjs --bin C:\duong\dan\fakt-utils.exe --smoke
node tools\run.mjs --bin C:\duong\dan\fakt-utils.exe --out results.json
node tools\run.mjs --bin C:\duong\dan\fakt-utils.exe --strict
```

- `--smoke`: chạy nhanh 155 file, mỗi bộ luật và mỗi nhóm trường hợp có ít nhất một file.
- `--strict`: so đúng từng mã lỗi với kết quả tham chiếu, không chỉ đạt hay không đạt.
- `--date 2027-03-10`: chạy với bộ luật sẽ có hiệu lực vào ngày đó.
- `--only peppol`: chỉ chạy file có chữ này trong đường dẫn.

Kết quả: `ok` là khớp. `FAIL` là lệch, cần xem. `look` là PDF chưa có kết quả tham chiếu cho phần PDF. `known` là chỗ bộ luật khác với lời văn của chính nó. `info` là file chưa có đáp án.

Muốn viết test trong Rust thì đọc `catalogue.json`: mỗi phần tử có `file`, `expected` và `expected_codes`.

## Có gì bên trong

| Định dạng | Tự tạo | Thu thập | Đạt | Không đạt | Khác |
|---|--:|--:|--:|--:|--:|
| EN 16931, UBL | 275 | 45 | 223 | 96 | 1 |
| EN 16931, CII | 273 | 77 | 239 | 110 | 1 |
| XRechnung, UBL | 39 | 320 | 74 | 281 | 4 |
| XRechnung, CII | 39 | 143 | 73 | 108 | 1 |
| Peppol BIS (có Úc, New Zealand, Singapore, tự lập hóa đơn) | 109 | 43 | 69 | 83 | 0 |
| Factur-X và ZUGFeRD, chỉ XML | 51 | 32 | 72 | 11 | 0 |
| PDF Factur-X, ZUGFeRD và PDF lỗi | 82 | 51 | 94 | 6 | 33 |
| Pháp CTC, theo EN 16931 | 58 | 0 | 58 | 0 | 0 |
| Pháp CTC mở rộng | 4 | 33 | 36 | 1 | 0 |
| Pháp, thông báo trạng thái (CDAR) | 0 | 80 | 76 | 4 | 0 |
| Pháp Flux 1 | 16 | 0 | 12 | 4 | 0 |
| Pháp Flux 10 | 10 | 0 | 5 | 5 | 0 |
| Định dạng app chưa có bộ luật | 26 | 75 | 0 | 1 | 100 |
| XML hỏng | 33 | 2 | 2 | 2 | 31 |

| Trường hợp (phần tự tạo, một file có thể thuộc nhiều nhóm) | Số file |
|---|--:|
| Mỗi file cố ý sai một điểm (`single-rule`) | 264 |
| Loại chứng từ (`document-type`) | 125 |
| Quy định từng nước (`country`) | 99 |
| Loại thuế và thuế suất (`vat`) | 96 |
| Chữ Việt, Ả Rập, emoji, văn bản dài (`text`) | 53 |
| PDF có lỗi (`pdf-defect`) | 48 |
| Thanh toán (`payment`) | 43 |
| Tiền tệ (`currency`) | 41 |
| XML hỏng, DOCTYPE, lồng quá sâu (`broken-xml`) | 35 |
| File đính kèm (`attachment`) | 32 |
| Định dạng chưa hỗ trợ (`unsupported`) | 27 |
| Số tiền biên: 0, âm, rất lớn (`amount`) | 25 |
| Giảm giá và phụ phí (`allowance-charge`) | 24 |
| Bảng mã ký tự (`encoding`) | 22 |
| Thông tin các bên (`parties`) | 22 |
| Phiên bản cũ của chuẩn (`version`) | 21 |
| Ngày tháng (`date`) | 18 |
| File lớn, nhiều dòng (`size`) | 16 |
| Cách viết XML khác nhau (`xml-form`) | 12 |

- `generated/`: file tự tạo. Bên mua, bên bán và mã số đều hư cấu, và PDF có dòng chữ đỏ ghi rõ là dữ liệu test. Vài mã số hư cấu có số kiểm tra đúng, nên có thể trùng ngẫu nhiên với mã có thật.
- `collected/`: bản sao nguyên vẹn từ nguồn công khai, chỉ đổi tên file.
- `catalogue.csv` và `catalogue.json`: danh mục.
- `extra-sources.json`: 677 mẫu không đóng gói kèm, chỉ có nguồn. `node tools\fetch-extra.mjs` tải về thư mục `extra/`.
- `LICENSES/`: giấy phép của từng nguồn.

## Đọc danh mục

- `expected`: kết quả mong đợi. Với file tự tạo, đáp án này do người soạn đặt theo chuẩn. Với file thu thập, đáp án theo lời của nguồn. `open` hoặc `unstated` nghĩa là không có đáp án chắc chắn.
- `seen`, `seen_codes`: kết quả thật khi chạy bộ luật ngày 24/12/2026. Hai cột này tách riêng khỏi `expected`.
- `seen_2027_03_10`: kết quả với bộ luật ngày 10/3/2027.
- `expected_france`, `seen_france`: dành cho chế độ kiểm tra Pháp CTC. Lệnh `fakt-utils validate` không bật chế độ này, nên các file `france-ctc` chỉ được so theo EN 16931.
- `validated`: `yes` là cả file đã được kiểm tra (1778). `xml-only` là PDF chỉ kiểm tra phần XML bên trong (100). `no` là chưa kiểm tra được (38).

## Kết quả tham chiếu lấy từ đâu

Từ chính các file luật nằm trong repo `fakt-utils-rust`, nhưng chạy bằng công cụ khác: Saxon cho Schematron và libxml2 cho schema. Kết quả này đã được so với kết quả Java có sẵn trên 4 file và khớp. App Rust và app Java chưa được chạy trên bộ này.

Chưa kiểm tra:

- PDF/A-3 và các luật BR-HYBRID của PDF. Cột `expected` của PDF là chủ ý khi tạo file, chưa có công cụ nào xác nhận.
- Hình hiển thị, trích xuất, sửa và lưu hóa đơn.

## Những điểm nên biết khi test

- **Hy Lạp:** bộ luật EN 16931 1.3.17 từ chối mã thuế bắt đầu bằng `EL`, dù lời văn của luật BR-CO-09 cho phép. Peppol 2026.11 cũng vậy, từ ngày 22/2/2027.
- **EN 16931:2026:** một số mẫu mới của KoSIT đã dùng mã này. App chưa có bộ luật cho nó.
- **EHF 2.0 của Na Uy:** mã nhận dạng có chữ `extended`, nên theo mã nguồn, app chuyển nhầm sang luật Pháp.
- **Đổi luật:** Factur-X 1.10 và ZUGFeRD 2.6 thay bản hiện tại từ 4/1/2027, Peppol 2026.11 từ 22/2/2027. Test không cố định `FAKT_UTILS_REFERENCE_DATE` có thể đổi kết quả vào các ngày đó.
- **DOCTYPE:** app phải từ chối. Công cụ tham chiếu lại đọc được, nên `seen` có thể ghi `valid`.

## Còn thiếu

- Đơn hàng, phiếu giao và phong bì SBDH của Peppol, vì bộ này chỉ gồm hóa đơn. Vài mẫu có trong `extra-sources.json`.
- PDF quét và PDF do phần mềm kế toán thật tạo ra.
- Mẫu đầy đủ cho các định dạng app chưa có bộ luật, như FatturaPA, KSeF hay hóa đơn điện tử Việt Nam. Ở đây chỉ có file rút gọn để thử việc nhận dạng.

## Giấy phép

Mọi file trong `collected/` đến từ nguồn cho phép phân phối lại: Apache-2.0, EUPL-1.2, MIT, BSD-3-Clause hoặc WTFPL. Phần lớn 677 mẫu còn lại không đóng gói vì nguồn không ghi rõ điều đó, hoặc vì file có tên tổ chức thật. Cột `why_not_in_zip` ghi lý do từng file. Hai mẫu chứa chuỗi thử virus EICAR cũng chỉ có nguồn, và công cụ tải sẽ bỏ qua chúng.
