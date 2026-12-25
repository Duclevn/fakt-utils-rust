# Đối chiếu bốn tính năng với Java v2.4.9

Ngày 24/12/2026 trên nhánh `slint-views`. Em dùng JDK 25 chạy trực tiếp [FeatureProbe.java](tools/feature-parity/FeatureProbe.java) với `C:\AI\Fakt-utils-release\facturx-cli\target\fakt-utils-cli-2.4.9.jar`, SHA-256 `a902b51c993e6311d91a0c1a31a7970732757e2f97214836b27c200fe333eae6`. HEAD của cây Java là `d310e65ba977e7f18c661b307ba96bad9d04410c`. Em chỉ đọc cây đó. Tất cả tệp ghi đè đều là bản thử trong kho Rust. Các con số sau tính theo lượt, có đầu vào trùng nhau. Chúng không đo tỷ lệ lỗi ngoài thực tế.

| Nhóm | Kết quả sau sửa |
|---|---|
| Xác thực PDF | 109/109 khớp kết luận và tập mã đã so. 19 được chấp nhận, 90 bị bác. |
| Ghi PDF | Cùng ghi 20, cùng từ chối 7. Hai bộ xác thực chấp nhận cả 40 PDF tạo được. |
| Chuyển đổi | 527 UBL → CII và 495 CII → UBL trùng từng byte XML. Cùng từ chối 22 UBL và 29 CII. Rust báo thêm mất dữ liệu ở 45 lượt. |
| Ẩn danh | Trong 62 lượt, Java còn dấu nhận dạng đã cài ở 15 lượt. Rust ban đầu còn 13. Rust nay xuất cả 62 bản. 58 bản không còn các dấu đó, 4 bản còn và nói rõ phải xem chỗ nào. |

## 1. PDF/A và hóa đơn lai

[Danh sách từng ca và kỳ vọng Java](tools/feature-parity/pdf.tsv) ghi tên tệp, có qua hay không và tập `tầng:mức:mã`. Tính mọi mức của Kaltblut, kể cả INFO, và mọi phát hiện ngoài INFO của các tầng khác. Không so số lần lặp, thứ tự, tọa độ đối tượng hay câu chữ. Ví dụ Java báo 100 lỗi khi mất ToUnicode, Rust gộp theo phông và mã. Trong tập này có 63 mã VERAPDF và 9 mã BR-HYBRID. veraPDF nằm sẵn trong JAR và được Kaltblut gọi. Chưa có kết luận độc lập từ một bộ máy thứ ba.

Em tạo Factur-X từ [CII mẫu](tools/feature-parity/base.xml) và ZUGFeRD XRECHNUNG từ UBL Đức. [Bộ thử Rust](crates/fakt-core/tests/feature_parity.rs) và [vera_corpus](crates/fakt-core/examples/vera_corpus.rs) thay từng thành phần của Factur-X. Hai bên đọc cùng tệp. Có XMP sai cú pháp, sai tên, phiên bản, cấp tuân thủ, thiếu XML, XML rỗng hoặc hỏng, thiếu EF, UF, Names, AF, AF lặp, sáu biến thể AFRelationship, mất phông, mất hồ sơ màu, chữ ký giả lập, annotation, action, form, ảnh, dữ liệu sau EOF. PDFBox tạo hai tệp mã hóa.

- **Rust từng cho qua tệp mã hóa có mật khẩu mở trống.** lopdf tự mở rồi bỏ khóa Encrypt. [Bộ kiểm tra PDF/A](port-java-to-rust/verapdf/src/model.rs) nay xét cả trạng thái mã hóa ban đầu và báo `VERAPDF-6.1.3-2`. Tệp phải nhập mật khẩu dừng với `PDF-XML`, hết lỗi thừa `KALTBLUT-ERROR`.
- **Rust từng cho qua khi xóa ToUnicode.** [Bộ kiểm tra PDF/A](port-java-to-rust/verapdf/README.md) kiểm tra mã ký tự thực sự được vẽ với Identity-H/V. Thiếu ánh xạ hoặc chỉ ánh xạ một phần báo `6.2.11.7.2-1`, ánh xạ về U+0000 báo thêm `6.2.11.7.2-2`. PDF/A-3B thiếu bảng vẫn qua như Java. Xóa CIDToGIDMap của CIDFontType2 kích hoạt bốn mã trong bảng. Kiểm tra này suy ra các hệ quả khi thiếu bảng, chưa đo bề rộng từng glyph trong mọi phông.
- Java vẫn cho qua `rel-Invalid` với cảnh báo BR-HYBRID-11. Đổi cấp XMP từ EN 16931 sang BASIC trong `level` cũng qua. Thiếu Names vẫn còn đường AF. Anh không nên lấy việc qua các ca này làm bằng chứng mọi trường đã nhất quán.

**Từ 25/12/2026** phần PDF/A là bản chuyển đầy đủ của veraPDF trong crate [verapdf](port-java-to-rust/verapdf/README.md), thay cho phần viết một nửa trước đó. Số liệu so nằm trong [RULE-PARITY.md](RULE-PARITY.md). Chưa kiểm chữ ký thật, chuỗi tin cậy hoặc tính toàn vẹn mật mã của chữ ký trong PDF.

## 2. Ghi, tạo và sửa vỏ PDF

[Bảng kết quả ghi](tools/feature-parity/writes.tsv) dùng lưu nghiêm ngặt, tạo Factur-X từ UBL và CII, ZUGFeRD XRECHNUNG, PDF ẩn danh và bản riêng bỏ chữ ký giả lập. Có cả sửa tệp mất XMP, mất XML, thiếu AF, thiếu EF và thiếu OutputIntents. Mỗi bên xác thực cả đầu ra của mình và bên kia. Em so XML chính trích ra từng byte, kiểm tra riêng XML đã sửa với đầu vào, so XMP, các chuỗi Info, tên tệp và AFRelationship ở cây tên. Em loại thời điểm, UUID và khác biệt nhãn phần mềm tạo tệp giữa Mustang và fakt-utils. Chưa so mọi tệp phụ, mọi khóa PDF, bố cục, ảnh trang hoặc tệp PDF từng byte.

**Lỗi mất bảo vệ đã sửa.** Rust từng thay tệp mã hóa mở được bằng mật khẩu trống bằng PDF không mã hóa. [Hàm ghi chung](crates/fakt-core/src/pdf_save.rs) nay từ chối. Bảy lượt từ chối gồm XML không hợp lệ, hai ca phông, hai ca mã hóa và hai ca chữ ký. Bản đầu vào của thao tác ghi đè bị từ chối vẫn nguyên từng byte.

**Giới hạn chung của Java và Rust.** Khi lưu `good.pdf`, XML đổi từ `INV-2026-0042` thành `EDIT-542` nhưng Info/Title và tiêu đề XMP vẫn mang số cũ. Cả hai bộ xác thực đều cho qua. Lưu XML giữ trang PDF gốc. Nếu anh cần thay thông tin hiển thị hoặc ẩn danh thì phải tạo lại PDF. Em không tự sửa tiêu đề của tài liệu gốc vì làm vậy vẫn để nội dung trang cũ.

## 3. Chuyển đổi và mất dữ liệu

Em dùng 264 đầu vào UBL/CII mà Java nhận dạng từ bộ thử luật, 34 mẫu theo quốc gia và định dạng gồm cả hóa đơn điều chỉnh, [mẫu đầy đủ các trường nghiệp vụ của dự án](crates/fakt-core/tests/data/complete-ubl-invoice.xml) và các biến thể. Có thẻ, chuyển khoản, trích nợ, nhiều tham chiếu, mã phân loại, hai đồng tiền, thuế, phụ phí, giảm giá, hàng hóa, tài liệu đính kèm, Unicode và số dài. Đầu ra Java của 268 ca thành công được đưa ngược lại làm đầu vào chung. Em còn thay riêng từng giá trị lá và thuộc tính trên mẫu rộng và bản CII do Java sinh, 271 lượt UBL và 249 lượt CII. Một số biến thể cố tình sai nghiệp vụ. Từ chối được so theo quyết định, chưa so thông báo.

[Bảng 164 trường](tools/feature-parity/terms.tsv) cho biết mã BT, mẫu và giá trị đầu tiên trong UBL rồi CII. [Cách thống kê](tools/feature-parity/terms.ps1) dùng 125 đường dẫn từ [bảng của ứng dụng](crates/fakt-views/en16931-bt-paths.json) và bổ sung các nhánh còn lại, gồm cả thuộc tính, cấp dòng, cấp hóa đơn và điều kiện phân biệt phụ phí với giảm giá. Trong phạm vi BT-1 đến BT-165, bỏ số 4 không có trong bộ ánh xạ, cả 164 đều có dữ liệu ở hai cú pháp qua bốn mẫu `full`, `transfer`, `debit`, `vatdate`. BT-8 dùng 35 trong UBL và 29 trong CII. Bảng cho biết có dữ liệu, riêng việc đối chiếu XML so cả những lần xuất hiện sau. Những mã ngoài phạm vi này, kể cả các bổ sung năm 2026, chưa được kiểm kê đầy đủ.

**Trước sửa có 43 lượt lệch**, gồm 22 lượt đầu và 21 lượt chiều ngược. Kiểu thập phân dựa trên i128 không chứa được hệ số dài. Đọc lỗi thành giá trị trống làm rơi cả trường, chẳng hạn đơn giá `100.0200000000000000000000000000000001`. Một số ca bị từ chối. [Đầu đọc JAXB](crates/fakt-core/src/convert/jaxb_in.rs) và hai bộ chuyển nay dùng [thập phân độ chính xác tùy ý](crates/fakt-xpath/src/decimal.rs), giữ số chữ số sau dấu thập phân khi Java giữ, bỏ số 0 cuối khi Java bỏ. Có [kỳ vọng CII](tools/feature-parity/precise-cii.xml) và [kỳ vọng UBL](tools/feature-parity/precise-ubl.xml) lấy từ JAR.

[Phép dò dấu riêng](tools/feature-parity/markers.mjs) theo dõi 370 chuỗi duy nhất trong các ca thay một giá trị. Java giữ 315 chuỗi trong XML, báo mất 14 và không báo 41 chuỗi biến mất. Rust đã cảnh báo đủ 41 ca này. Dữ liệu đánh dấu cố ý gồm cả mã không hợp lệ. Phép dò kiểm tra có mặt ở đâu đó, chưa khẳng định đúng vị trí hoặc đúng số lần.

Sau sửa số học, 1.020 XML đầu tiên trùng từng byte, danh sách mất dữ liệu cũng trùng nguyên thứ tự. Hai lượt bổ sung cho BT-8 đưa tổng lên 1.022. Ngoài so byte, bài thử đọc tên mở rộng, độ sâu, thứ tự, giá trị lá và thuộc tính. **Java vẫn có mất mát im lặng.** Ví dụ `schemeAgencyID="AGENCY998"` biến mất, giá trị tiền tệ ở cấp khoản tiền có thể khác đồng tiền chung, mã thuế lạ bị quy về FC và một số TypeCode của tài liệu tham chiếu bị bỏ. [Bộ báo mất dữ liệu](crates/fakt-core/src/convert/loss.rs) giữ danh sách Java rồi nối các cảnh báo bổ sung. [45 lượt khác Java có chủ đích](tools/feature-parity/extra.tsv) gồm 35 lượt về tiền tệ, 1 về cơ quan cấp mã, 5 về loại tài liệu và 4 về mã thuế. Không tự đoán giá trị thay thế. Không có nghĩa chuyển ngược sẽ phục hồi bản gốc.

Ví dụ ở `full`, UBL có hai tham chiếu hóa đơn trước. Java và Rust giữ `PREC-2`, báo mất `PREC-1`, ngày `2025-11-01` và mạng thẻ `card-net`. Khi đưa CII này trở lại UBL, hai bên báo mất `seller-id-2` và `sepa-creditor`.

Chưa kiểm kê độc lập từng BT của mọi phiên bản EN 16931, mọi tổ hợp lặp hoặc phần mở rộng quốc gia. Việc so giá trị và đếm số lần xuất hiện có thể bỏ sót hai trường tráo vai, mã trùng ở vị trí khác hay mất thuộc tính ngoài nhóm đã kiểm tra. Độ chính xác tùy ý ở đây áp dụng cho chuyển đổi, chưa kiểm toán các phép tính khác trong ứng dụng.

## 4. Ẩn danh

[Bảng từng ca](tools/feature-parity/redaction.tsv) ghi tên, cách đầu ra Rust so với Java và cờ Java còn dấu nhận dạng của phép dò. Có 34 mẫu tạo sẵn, 6 hóa đơn nhiều trường ở hai cú pháp và 22 ca tập trung vào rò rỉ. Một số đoạn chèn cố tình nằm ngoài lược đồ. Cột cuối chỉ xét các chuỗi trong `PERSONAL`.

- **15 bản Java còn dấu nhận dạng.** Hai ca còn bình luận và chỉ thị xử lý XML, hai ca có tên công ty trong mô tả dài hơn, hai ca giữ dữ liệu riêng ở phần mở rộng. Chín ca còn trường địa chỉ, liên hệ, thuộc tính, URI tệp đính kèm hoặc tên tệp ngoài. Ví dụ nội dung nhị phân đã được thay nhưng thuộc tính `uri` vẫn trỏ về địa chỉ cũ. Rust trước sửa cũng lọt 13 ca, trừ hai ca bình luận và chỉ thị.
- [Bộ ẩn danh Rust](crates/fakt-core/src/anonymize.rs) lọc thuộc tính mô tả, thay thêm thông tin liên hệ, địa chỉ, tên tệp, định danh hàng riêng của người mua và người bán, mã dòng dạng tự do. Sau khi ghép lại văn bản, Rust dò cả giá trị nằm trong chuỗi dài hơn, bỏ qua hoa thường và gộp khoảng trắng. Nếu còn thông tin đã biết hoặc có phần tử thuộc không gian tên ngoài nhóm hỗ trợ, Rust vẫn tạo bản sao và ghi số dòng, tên phần tử cần xem lại, không lặp lại giá trị (theo quyết định ngày 24/12/2026: ẩn danh ở mức tương đối, người dùng tự xem và sửa). Ghi chú có ở năm ngôn ngữ và trong `fakt-utils anonymize`. Java từ chối khi tên một bên đứng riêng ở chỗ khác, và không nói gì khi tên nằm trong câu dài hơn hoặc trong phần mở rộng. Rust có thể nhắc thừa khi giá trị ngắn trùng từ thông thường.
- Sau sửa, 41 bản trùng byte, 2 bản trùng giá trị sau khi bỏ bình luận và chỉ thị, 15 bản khác do che thêm dữ liệu. 4 bản trùng byte với Java nhưng còn dấu đã cài (tên công ty trong mô tả, phần mở rộng lạ), kèm ghi chú (`same, told`). Không còn dấu đã cài trong 58 bản kia. Em kiểm tra cả tài khoản, BIC, mã ủy nhiệm, thẻ, số hóa đơn, tên riêng, địa chỉ, điện thoại, email, mã số thuế, tên và nội dung đính kèm. Cả hai bên đều thay nội dung mẫu đính kèm. Em thử riêng trường hợp số hóa đơn lặp ở mã dòng.
- Trên cùng CII mẫu, em kiểm tra XML nhúng, XMP, Info và chữ trên trang do PDFBox trích từ hai bản PDF ẩn danh. Tác giả thành `Anonymized Party`, số hóa đơn hiển thị thành `ANONYMIZED-DOC-ID`. Đây là PDF dựng lại từ XML đã che. Không có bằng chứng quy trình lưu XML vào PDF gốc xóa thông tin cũ.

**Anh vẫn cần xem lại trước khi chia sẻ.** Tên hàng, mô tả tự do, mã sản phẩm chuẩn, mã dòng số ngắn, thuộc tính phân loại giữ lại, ngày, số tiền, quốc gia và tổ hợp các giá trị có thể nhận diện người hoặc giao dịch. Chưa chứng minh nhận diện mọi biến thể Unicode, tên viết tắt, thông tin bị chia giữa nhiều trường, dữ liệu mã hóa tùy ý, nội dung trong ảnh, lớp ẩn, mọi luồng PDF hoặc lịch sử sửa tệp. Chưa chứng minh mọi bản đã che vẫn hợp lệ theo mọi hồ sơ.

## Kiểm thử và chạy lại

**540 bài qua**, gồm 521 bài workspace ngoài Slint và 19 bài Slint, không tính các lần chạy con của cùng một bài. Slint ban đầu trượt bài so danh sách thư viện. Commit trước `34d02ed` đã đổi cách tính thập phân. Em cập nhật [libraries.tsv](crates/fakt-slint/libraries.tsv) theo cây phụ thuộc thực tế, bỏ `rust_decimal`, thêm `num-bigint` và `num-integer`. Không đổi Cargo.toml, Cargo.lock hoặc cài thêm gì. Cả 7 bài đánh dấu bỏ qua ở lệnh thông thường, gồm bài xuất đầu vào XML, đều được chạy riêng qua công cụ đối chiếu. [Đối chiếu luật](RULE-PARITY.md) vẫn qua 262 lượt XML và 22 lượt SBDH theo kỳ vọng đã lưu. Em không chạy lại toàn bộ khâu kiểm kê JAR, registry và tệp luật của báo cáo trước.

Từ gốc kho Rust với JDK 25, Node và bộ nhớ đệm Cargo hiện có. [Công cụ đối chiếu](tools/feature-parity/audit.mjs) chạy tuần tự từng lệnh, không ghi vào cây Java. JVM chạy dịch vụ có giới hạn heap 820 MiB. Dữ liệu tạm ở `target/feature`, các tệp xuất từ bộ luật ở `target/rule-parity`. Bộ thử Cargo thông thường dùng hai PDF và hai XML kỳ vọng đã lưu từ Java. Các bài có `#[ignore]` được công cụ gọi riêng với dữ liệu mới.

```powershell
$bin = 'C:\Users\ducle\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin'
$env:Path = "$bin;$env:JAVA_HOME\bin;$env:Path"
$env:RUST_TEST_THREADS = '1'
$env:RAYON_NUM_THREADS = '1'
node tools/feature-parity/audit.mjs
cargo --offline test -j 1 --workspace --exclude fakt-slint --no-fail-fast
cargo --offline test -j 1 -p fakt-slint
```

Để kiểm lại [bảng trường](tools/feature-parity/terms.tsv), chạy các lệnh trong [terms.ps1](tools/feature-parity/terms.ps1) từ gốc kho sau khi chạy công cụ Node. Kết quả ở `target/feature/terms.tsv`. Trên máy này PowerShell chặn chạy trực tiếp tệp .ps1 nên em đã chạy phần lệnh trong phiên PowerShell hiện tại, không đổi chính sách hệ thống.
