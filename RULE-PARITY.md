# Đối chiếu luật xác thực XML với Java CLI v2.4.9

Ngày kiểm tra 24/12/2026. **Rust khớp Java CLI trên cả 292 ca XML** về kết luận, tuyến nhận dạng, phiên bản, tập mã lỗi và cảnh báo theo tầng và mức. Trong đó, Java bác 220 ca và chấp nhận 72 ca. **Không còn ca Rust cho qua khi Java bác** trong tập này. Đối chiếu riêng 22 ca phong bì SBDH cũng khớp kết luận và mã từng bước. Một bước trung gian khác trạng thái khi có hai hóa đơn trong cùng phong bì.

| Phép so với Java CLI | Số ca | Rust cho qua sai | Rust bác sai | Cùng kết luận nhưng khác mã, mức hoặc tuyến |
|---|---:|---:|---:|---:|
| Trước khi sửa | 159 | 7 | 0 | 4 |
| Chạy lại 159 ca ban đầu | 159 | 0 | 0 | 0 |
| Ca XML bổ sung | 103 | 0 | 0 | 0 |
| Ca về khai báo XML (thêm sau RC1) | 30 | 0 | 0 | 0 |
| Chạy trực tiếp các bộ luật SBDH | 22 | 0 | 0 | 0 |

Các ca XML gồm 213 nội dung khác nhau theo SHA-256. Một nội dung có thể được thử với nhiều hồ sơ, ngày hoặc phiên bản. Tập thử được chọn để tìm sai lệch. Các số liệu không ước lượng tần suất lỗi trong thực tế.

## Chuẩn và cách kiểm tra

- Chuẩn là `facturx-cli/target/fakt-utils-cli-2.4.9.jar` của `C:\AI\Fakt-utils-release`, tag `v2.4.9`, commit `d310e65ba977e7f18c661b307ba96bad9d04410c`. Rust được kiểm tra trong thư mục hiện tại, trên nhánh `slint-views`, gồm cả các thay đổi chưa commit. Báo cáo ban đầu dùng commit `11a4fd169a50bc6880a5d9f73fec9b12261939a6`.
- [Bộ thử Rust](crates/fakt-core/tests/rule_parity_java.rs) và [các biến thể bổ sung](tools/rule-parity/extra.rs) tạo đầu vào. [Probe.java](tools/rule-parity/Probe.java) chạy trên JDK 25, gọi `FacturxService.validateXml` của Java để tạo [java.tsv](tools/rule-parity/java.tsv). Rust chạy `fakt_core::validate_xml`. Kỳ vọng lấy từ Java. Cả hai bên nhận cùng byte XML, hồ sơ, ngày tham chiếu và yêu cầu phiên bản.
- So từng ca theo việc có lỗi chặn, VESID, phiên bản thực dùng, mặc định khi khác bản đã chọn, các tuyến France CTC và tập `tầng:mức:mã`. Tính cả `RULES-NOT-RUN`. Lỗi kỹ thuật cũng chặn nhưng không được thay thế phát hiện nghiệp vụ. Không so thứ tự, số lần lặp cùng mã, văn bản tiếng Anh, vị trí hoặc toàn bộ INFO.
- [desktop.tsv](tools/rule-parity/desktop.tsv) và [differences.tsv](tools/rule-parity/differences.tsv) vẫn ghi kết quả desktop để kiểm toán. Desktop thiếu phiên bản ở `en-retired-clean`, `en-retired-endpoint`, `en-retired`, `fx-retired`, `fr-old` nên trả `RULE-SET-VERSION-UNAVAILABLE`. Chỉ `en-retired-clean` đổi kết luận. Rust tiếp tục chạy các phiên bản cũ giống CLI. Không lấy các khác biệt đóng gói này làm điều kiện bác Rust.

- [Parsing.java](tools/rule-parity/Parsing.java) ghi lại những gì bộ đọc XML của Java nhận và từ chối: 556 tài liệu nhỏ trong [parsing.tsv](tools/rule-parity/parsing.tsv) và 1.024 tên bảng mã trong [encodings.tsv](tools/rule-parity/encodings.tsv). [xml_parity.rs](crates/fakt-core/tests/xml_parity.rs) giữ Rust theo đó. 11 tài liệu khác có chủ ý, liệt kê kèm lý do trong bài thử. Không ca nào Rust nhận khi Java từ chối.

## Những lỗi đã sửa

| Nhóm | Kết quả đã kiểm chứng |
|---|---|
| Giá vượt biên | `precision` và `price-below` đều báo `PEPPOL-EN16931-R120`. Giá đúng biên 100,02 vẫn hợp lệ, kể cả khi có nhiều số 0 cuối. `quantity-edge` kiểm tra phần lẻ rất nhỏ ở số lượng. |
| Số lớn | `bis-huge` báo lỗi R120. `xr-huge` giữ lỗi `BR-DE-8`, `BR-DE-9` và cảnh báo `BR-DE-TMP-32`, R120. Không còn `PHIVE-ERROR` thay các phát hiện này. Đã thử thêm số 85 chữ số trong giá, lượng, tiền dòng, thuế và tổng tiền UBL, CII. |
| Nhận dạng | `profile-nbsp`, `profile-em`, `profile-narrow` bị bác với `VESID-NOT-DETERMINED`. Dấu cách ASCII và tab vẫn được bỏ ở biên. |
| Cảnh báo | `iban-nbsp`, `iban-em`, `iban-narrow` có thêm `DE-R-019` đúng mức WARNING. Khoảng trắng XML trong IBAN không gây cảnh báo này. |
| Thuộc tính XSI | Trên phần tử không cho phép nil, cả `true`, `1`, `false`, `0` và giá trị sai đều bị bác. Thuộc tính XSI lạ, kiểu không liên quan, kiểu cha, tiền tố chưa khai báo và URI có mã phần trăm sai đều bị bác với `XSD` và `RULES-NOT-RUN`. Đúng kiểu có dấu cách vẫn qua. Java chấp nhận `schemaLocation` chỉ có một URI trong ca `location-odd`. |
| Ngày và phiên bản | `peppol-post` dùng 2026.5 giống Java dù đặt ngày tham chiếu 22/02/2027. Factur-X và ZUGFeRD chuyển phiên bản theo ngày tham chiếu 04/01/2027. Kiểm tra cả ngày không tồn tại, ngày viết thiếu số 0, năm nhuận và chọn bản tường minh. |

**Số học.** [XPath](crates/fakt-xpath/src/decimal.rs) dùng số nguyên độ dài tùy ý và số chữ số thập phân. Phân tích hằng, ép kiểu, cộng, trừ, nhân, so sánh và làm tròn không còn phụ thuộc giới hạn của `rust_decimal` hoặc `i128`. Phép chia thập phân theo `Calculator.internalDecimalDivide` của Saxon 13 trong JAR, giữ ít nhất 18 chữ số sau dấu thập phân, làm tròn HALF_DOWN. [XSD](crates/fakt-xsd/src/datatypes.rs) so giới hạn và giá trị liệt kê dạng thập phân theo chữ số, tránh mất phần lẻ khi qua `f64`.

**Khoảng trắng và XSD.** DDD áp dụng quy tắc `String.trim()` của Java. Các đường dùng `String.strip()` như Flux và ngày tham chiếu phân biệt khoảng trắng không ngắt dòng. Các phép ép kiểu XPath, tách từ, biểu thức chính quy `\s` và `\S` trong XPath/XSD dùng bốn ký tự trắng XML. Hai ca `content-em`, `content-narrow` bị bác khi chèn khoảng trắng Unicode vào nội dung chỉ cho phép phần tử. [Bộ xác thực](crates/fakt-xsd/src/validate.rs) kiểm tra kiểu khai báo, quan hệ dẫn xuất, kiểu trừu tượng, thuộc tính bắt buộc cả khi nil, và nội dung phần tử. [Bài thử XSD](crates/fakt-xsd/tests/instance.rs) kiểm tra cả nhánh được phép.

**Chọn luật.** [registry.rs](crates/fakt-core/src/registry.rs) dùng ngày địa phương cho tuyến chọn theo ngày, hoặc `FAKT_UTILS_REFERENCE_DATE` tương ứng `peppolutils.referenceDate` bên Java. Ngày sai quay về hôm nay. Bản mới nhất đã có hiệu lực được chọn, hoặc bản cũ nhất nếu chưa bản nào bắt đầu. Riêng `latest-active`, PHIVE tra theo thời điểm thực trước khi ứng dụng xét bí danh. Mốc Peppol đăng ký lúc 00:00 UTC. Ngày tham chiếu không thay đồng hồ này. `latest` của EN chọn 1.3.17. XRechnung 3.0 ánh xạ sang 3.0.2 và có thể ghi đè mức phát hiện, như `BR-CL-23` trong `xr-unit`.

**Lỗi thực thi.** [Điều kiện và lựa chọn phần XML](port-java-to-rust/helger-phive/src/ves.rs) truyền lỗi phân tích, đánh giá XPath và chuyển sang boolean lên trên. Chỉ điều kiện thực sự sai mới cho kết quả không áp dụng. [Mẫu Schematron](port-java-to-rust/helger-phive/src/schematron.rs) truyền lỗi cả khi xét từng bước lẫn khi tính tập nút, không lưu lỗi thành tập rỗng. Đường xác thực dùng kết quả có thể báo lỗi của DDD. Lỗi DDD hoặc PHIVE chặn xác thực. Hủy theo yêu cầu vẫn dừng mà không tạo kết luận. [Bài thử gốc](crates/fakt-core/tests/rule_parity_engine.rs) và [bài thử bổ sung](port-java-to-rust/helger-phive/tests/engine_errors.rs) chủ động gây lỗi. Các thử nghiệm này không khẳng định từng lỗi đã xảy ra trên hóa đơn thực.

## SBDH và nạp chương trình

- Nạp được **314/314** điểm vào, gồm 67 XSD và 247 XSLT. `BusinessScope.xsd` tham chiếu `ScopeAttributes` trước khai báo. Rust giữ tham chiếu nhóm đến khi đọc xong các tài liệu, rồi kiểm tra nhóm thiếu và chu trình.
- **881/881** bước trong 365 VES trùng các trường đã đối chiếu, gồm 375 XSD và 506 XSLT. Trước khi sửa có 42 bước mất lựa chọn một phần tài liệu. [DumpRegistry.java](port-java-to-rust/helger-phive-rules/tools/DumpRegistry.java) và [rules_pack.rs](xtask/src/rules_pack.rs) giữ XPath và namespace dùng trong lựa chọn. Cả 42 bước yêu cầu đúng một phần tử, gồm 20 XSD và 22 XSLT. Bước kiểm tra toàn phong bì vẫn thấy cả header và nội dung. Các bước riêng dùng cây con có namespace kế thừa.
- [envelopes.tsv](tools/rule-parity/envelopes.tsv) do JAR CLI chạy trực tiếp qua `ValidationExecutionManager.executeValidation`. Rust gọi `helger_phive::execute` với cùng VES. 22 lượt chạy trên 12 nội dung, đủ 10 VES SBDH, gồm Invoice, CreditNote, tự lập hóa đơn và Singapore. 21 lượt bị bác, một lượt hợp lệ. Đã quan sát 17 mã riêng biệt, gồm `BR-CO-16` và các luật GST Singapore. Khi người gửi và người nhận không khớp, Java báo `BR-SBDH-1`, `BR-SBDH-2` với hóa đơn thông thường và `BR-SBDH-3`, `BR-SBDH-4` với hóa đơn tự lập. Hàm XSLT trả giá trị bằng `xsl:value-of` nay có thể chuyển nút văn bản sang kiểu boolean như trong `u:slack`.
- **Còn khác trạng thái trung gian** ở `double-body`. Java ghi VALID ở bước kiểm tra toàn phong bì. Rust ghi SKIPPED vì hai payload làm tham số nhận một giá trị trở nên mơ hồ. Cả hai cùng bác tại XSD của payload do số phần tử khác một và bỏ các bước sau. Chưa chứng minh tuyến DDD thông thường tự chọn các VES này.

## Độ phủ theo chiều phát hiện vi phạm

[coverage.tsv](tools/rule-parity/coverage.tsv) ghi cả 365 VES. Đường `validateXml` chọn 30 VES, trong đó 22 VES phát sinh mã lỗi nghiệp vụ. Tính riêng 10 VES chạy trực tiếp ở trên, còn 325 VES chưa được chạy trên tài liệu. Các số trong bảng dưới chỉ tính đường `validateXml`.

| Thước đo | 159 ca ban đầu | 262 ca hiện tại |
|---|---:|---:|
| Mã lỗi Java phân biệt trên tất cả VES | 129 | 182 |
| Mã cảnh báo Java phân biệt | 8 | 11 |
| Cặp VES và mã lỗi | 394 | 492 |
| Cặp VES và mã cảnh báo | 19 | 23 |
| Mã lỗi Peppol Invoice 2026.5 | 51 | 101 |
| Mã lỗi XRechnung UBL Invoice 3.0.2 | 33 | 58 |
| Mã lỗi EN CII 1.3.17 | 28 | 51 |

Rust đã phát hiện đủ 492 cặp lỗi và 23 cặp cảnh báo cùng mức. Các ca mới thay đổi loại thuế, giá, đơn vị, tiền tệ, chiết khấu, phụ phí, thông tin thanh toán và quốc gia. Ví dụ `local-DK` kích hoạt `DK-R-014`, `local-NL` kích hoạt `NL-R-003`, `NL-R-004`. Mã được gán cho VES theo đường dẫn XSLT của phát hiện Java. Không tính XSD, mã kỹ thuật, `invalid` và `valid`. Số ID tĩnh trong XSLT chỉ để tham khảo vì có luật dùng chung, bị lọc hoặc tạo ID động.

## Đối chiếu từng tệp và từng bước kiểm tra

[files.tsv](tools/rule-parity/files.tsv) liệt kê từng đường dẫn, JAR Maven, SHA-256 và kết quả cho CLI, desktop, Rust sau giải nén và văn bản. `=` nghĩa là trùng SHA-256 của Maven, `-` là thiếu, `= after LF` là trùng sau chuẩn hóa xuống dòng. [versions.tsv](tools/rule-parity/versions.tsv) ghi tọa độ Maven và hash bốn POM. [registry.tsv](tools/rule-parity/registry.tsv) ghi từng phiên bản bộ luật (VES), thứ tự thực thi, ngày bắt đầu, cờ deprecated, dừng khi lỗi, XSD phụ thuộc, XPath điều kiện, namespace và mức ghi đè. Cột cuối ghi trực tiếp dữ liệu Rust nếu khác.

Công cụ đọc `pom.properties` từ JAR CLI, mở JAR đúng tọa độ dưới `C:\Users\ducle\.m2\repository`, gọi `VesRegistries.create()`, yêu cầu từng provider tạo schema và lấy nguồn từ grammar pool của Xerces. Với XSLT, công cụ lấy đường dẫn do executor trả về và lần theo tham chiếu tĩnh `document()` hoặc `doc()` trong JAR. Không phát hiện `xsl:include/import` trên các stylesheet đã chọn. Công cụ giải nén độc lập 66 khối Zstandard, cắt theo offset và độ dài của `generated.rs`, rồi băm byte. Phương pháp không chứng minh được các URI dựng động bất kỳ.

| Tài nguyên được chọn | Maven và CLI | Rust trùng từng byte | Có trong desktop và trùng | Thiếu ở desktop |
|---|---:|---:|---:|---:|
| XSD kể cả import và include | 262 | 262 | 158 | 104 |
| XSLT Schematron đã biên dịch | 247 | 247 | 170 | 77 |
| XML bảng mã | 45 | 45 | 17 | 28 |
| Nguồn .sch chạy trực tiếp | 0 | 0 | 0 | 0 |
| **Tổng** | **554** | **554** | **345** | **209** |

Không có tệp luật VES chỉ ở Rust, thiếu ở Rust hay khác nội dung so với CLI. Cả 345 tệp desktop giữ lại đều trùng Rust. Có 234/365 VES đủ tài nguyên chính theo phép thử của desktop. 131 VES còn lại thiếu ít nhất một tài nguyên chính. Không suy ra từ đó rằng tất cả 234 VES đều chạy thành công.

- Năm JAR `phive-rules-*` cùng phiên bản **5.1.4** đóng góp lần lượt `zugferd` 252, `france` 90, `peppol` 83, `en16931` 50 và `xrechnung` 29 tệp. Phần còn lại gồm `ph-cii-d16b` và `ph-cii-d22b` 4.1.4 (4 và 8), `ph-ubl21` và `ph-ubl23` 10.3.0 (16 và 12), `ph-sbdh` 6.1.0 (6), cùng bốn JAR `ph-xsds-*` 4.1.2 cho CCTS, XAdES 1.3.2, XAdES 1.4.1 và XMLDSig (mỗi JAR một tệp).
- Java dùng phive 13.0.3, phive-rules-shared 2.0.0, ph-schematron 11.2.2 và Saxon-HE 13.1. 506 bước nghiệp vụ trỏ tới XSLT. Hai tệp `iso-schematron-2006.sch` và `iso-schematron-2016.sch` nằm trong `ph-schematron-api`, không phải luật hóa đơn được đăng ký. Nhóm `outside VES` liệt kê chúng cùng 110 XSD và một XSLT EDIFACT của các gói luật nằm ngoài tập sử dụng. Không tính stylesheet ẩn danh hóa hay trình bày.
- Hai XML nhận dạng `ddd/syntaxes.xml`, `ddd/value-providers.xml` của DDD 1.0.0 trùng sau đổi CRLF về LF. Bốn XSD rời của `helger-peppol/src/smp/client.rs:240–243` cũng trùng sau chuẩn hóa, dùng cho trả lời SMP. Chúng được ghi riêng trong nhóm `SMP` và không tính vào 554. Git ghi LF trong index và CRLF tại thư mục làm việc.
- `xtask/src/rules_pack.rs` tái tạo bảng Rust từ metadata, suy ra phụ thuộc XSD, trích mức và điều kiện, đóng gói nguyên byte. `helger-phive-rules/src/lib.rs` bỏ BOM và có thể thay byte UTF-8 lỗi. Không thấy thay đổi hash văn bản trên 554 tệp này.

### Phiên bản mới sẽ được phát hiện thế nào

`node tools/upstream/upstream.mjs status` báo thư viện nào có bản mới. [docs/UPSTREAM.md](docs/UPSTREAM.md) ghi các bước lấy bản đó và so lại với Java.

## So thêm ngày 25/12/2026

| Phép so với Java | Số ca | Khác kết luận |
|---|---:|---:|
| Hóa đơn thật bị sửa hỏng theo mọi cách ([mutations.mjs](tools/rule-parity/mutations.mjs)) | 33.522 | 0 |
| Hóa đơn thật bị sửa hỏng, chuyển đổi UBL ↔ CII | 22.784 | 0 |
| Gói hóa đơn thử (1.783 XML, 133 PDF) | 1.916 | 0 |
| PDF: kết luận xác thực của cả app | 3.202 | 0 |
| PDF của bộ mẫu veraPDF, đọc như 3a, 3b, 3u, 4f và như chúng tự khai | 2.906 | 0 |
| PDF có XMP sinh ngẫu nhiên | 1.061 | 0 |
| Lưu hóa đơn đã sửa vào PDF: lưu hay từ chối | 296 | 0 |
| Tra cứu Peppol trên mạng thật | 8 | 0 |

Java cũng xác thực lại các PDF mà Rust đã lưu và chấp nhận tất cả.

## Khác biệt có chủ ý hoặc đã biết

Trong 33.522 ca trên có một số ca mà chính bộ luật Java dừng giữa chừng vì lỗi. Rust gọi đúng tên luật bị vi phạm, và cả hai đều bác. Công cụ xếp riêng chúng là `java gave up`.

Không mục nào dưới đây làm Rust chấp nhận thứ Java từ chối.

- **Ngày trống khi chuyển đổi.** JAXB bên Java bỏ luôn phần còn lại của nhóm chứa ngày trống. Rust chỉ bỏ ngày đó.
- **PDF mã hóa.** Rust chỉ báo `VERAPDF-6.1.3-2`. Java giải mã rồi báo thêm lỗi khác, hoặc báo `VERAPDF-FLAVOUR`. Cả hai đều bác.
- **XMP có phần tử tên `xml:…`** bị Rust bác.
- **Biểu thức XPath lạ** mà JDK nhận, như `a:b:c`, không được Rust coi là XPath.
- **Hóa đơn EHF cũ của Na Uy** không được Rust nhận dạng. Java chạy nhầm bộ luật Pháp trên chúng. Cả hai đều bác.
- **Thứ tự phát hiện** của cùng một đối tượng PDF trong Java phụ thuộc mã băm ngẫu nhiên, nên không so.
- **Mạng Peppol.** Rust từ chối chữ ký hoặc chứng thư dùng CRL gián tiếp, CRL ký bằng khóa khác, SHA-3, DSA, P-521 và ECDSA-SHA224. Java có thể nhận.
- **Bản PDF hiển thị** ghi số và ngày theo ngôn ngữ của app. Java luôn dùng kiểu Anh.

## Điều chưa chứng minh

- Không có bằng chứng đồng nhất cho mọi luật, phiên bản, tổ hợp đầu vào hoặc mọi nhánh của một luật. Nạp chương trình thành công chỉ xác nhận khả năng nạp. Các mốc chuyển phiên bản theo đồng hồ thực chưa được quan sát ở mọi múi giờ. Sau ngày chuyển phiên bản, chuẩn đã lưu có thể cần chạy lại bằng đúng JAR CLI.
- Rust thực hiện một phần XPath, XSLT và XSD. Chưa kiểm chứng đầy đủ quy tắc Unicode, collation, phép trộn với double, ngày thiếu múi giờ, mọi dạng `anyURI`, `gMonth`, `gMonthDay`, `gDay`, nhóm thay thế và biểu thức chính quy XML Schema. Hàm chưa hỗ trợ gây lỗi chặn, không bao giờ làm một luật bị bỏ qua. Chưa kiểm tra chi phí tài nguyên với số dài sát giới hạn tệp.
- Các phép so ở trên cho thấy hai bên trả lời giống nhau trên những ca đã thử. Chúng không chứng minh điều đó cho mọi tệp.

## Chạy lại từ thư mục Rust

PowerShell, JDK 25, Node 26.13.0 và bộ nhớ đệm Cargo cục bộ. Chạy lần lượt. Công cụ đối chiếu gọi từng JVM riêng, ghi kết quả tạm trong `target/rule-parity`. Có thể xem đường dẫn và thông báo Java trong `messages.tsv` tại đó.

```powershell
$bin = 'C:\Users\ducle\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin'
$env:Path = "$bin;$env:JAVA_HOME\bin;$env:Path"
$env:RUST_TEST_THREADS = '1'
node tools/rule-parity/audit.mjs
cargo --offline test -j 1 --workspace --exclude fakt-slint
```

Bài `export_inputs` dùng để xuất đầu vào theo yêu cầu, được công cụ gọi riêng với `--ignored`. Khi so thường xuyên không thêm `--record`.
