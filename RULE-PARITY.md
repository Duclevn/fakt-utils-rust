**Không.** Anh chưa thể coi kết luận hợp lệ của Rust là tương đương Java v2.4.9. Em đã tái hiện **7 ca Rust cho qua mà cả Java CLI lẫn desktop đều bác**, gồm một ca sai số tiền, một ca nhận dạng nhầm hồ sơ và năm ca sai XSD. Desktop bác thêm một ca do không đóng gói phiên bản cũ. Em chưa chứng minh được các luật chưa kích hoạt, mọi phiên bản, toàn bộ cách diễn giải XPath/XSD hay kết luận cho cả tệp PDF lai.

# Đối chiếu luật xác thực XML ngày 24/12/2026

| So với Rust | Số ca | Java hợp lệ | Rust hợp lệ | Khác kết luận | Khác mã, mức, tầng hoặc tuyến nhưng cùng kết luận |
|---|---:|---:|---:|---:|---:|
| Java CLI | 159 | 34 | 41 | 7 | 4 |
| Java desktop | 159 | 33 | 41 | 8 | 8 |

Không có ca nào Java cho qua mà Rust bác. Có 113 nội dung XML khác nhau theo SHA-256. Một nội dung có thể được chạy với nhiều hồ sơ, ngày hoặc phiên bản. Đây là bộ thử có chủ đích tìm sai lệch. Các tỷ lệ trên không ước lượng tần suất lỗi ngoài thực tế.

**Khuyến nghị cho anh** là giữ Java v2.4.9 làm chuẩn trước khi dùng kết luận Rust để cho phép lưu nghiêm ngặt. Ưu tiên sửa các ca chấp nhận sai dưới đây. Khi thiếu phiên bản hoặc gặp lỗi máy thực thi, giao diện cần phân biệt “chưa kiểm tra được” với “vi phạm luật nghiệp vụ”.

## Bằng chứng và phạm vi

- Rust `slint-views` và `slint` cùng commit `11a4fd169a50bc6880a5d9f73fec9b12261939a6`. Java `C:\AI\Fakt-utils-release`, tag `v2.4.9`, commit `d310e65ba977e7f18c661b307ba96bad9d04410c`.
- Em chạy [Probe.java](tools/rule-parity/Probe.java) bằng JDK 25 trên hai classpath riêng, lần lượt dùng `facturx-cli/target/fakt-utils-cli-2.4.9.jar` và `facturx-desktop/target/fakt-utils-2.4.9.jar`. Mỗi ca gọi trực tiếp `FacturxService.validateXml`. Khi chạy riêng ca `precision`, nhật ký nạp lớp của JVM ghi nhận `SaxonXsltProcessor` và `net.sf.saxon.trans.XsltController` từ JAR CLI. Không chạy Maven, không ghi vào thư mục Java hoặc Maven.
- [rule_parity_java.rs](crates/fakt-core/tests/rule_parity_java.rs) tạo đầu vào từ bốn XML có sẵn trong `crates/fakt-core/tests/data`, các biến thể sửa có chủ đích và XML nhỏ tự tạo. Em chạy Java để lấy toàn bộ kết quả chuẩn, không lấy kỳ vọng từ kết quả Rust. Rust gọi `fakt_core::validate_xml`, đi vào cùng `validate_checked` với đường kiểm tra XML của ứng dụng tại `crates/fakt-app/src/checks.rs:135` và `crates/fakt-core/src/validate.rs:44–73`.
- [Chuẩn Java CLI](tools/rule-parity/java.tsv) và [chuẩn Java desktop](tools/rule-parity/desktop.tsv) ghi tên ca, SHA-256 XML, hợp lệ, các VESID và tập `tầng:mức:mã`. [Toàn bộ sai lệch](tools/rule-parity/differences.tsv) ghi từng phía, gồm cả mã chỉ xuất hiện ở một bên. Em so tập mã lỗi, cảnh báo và `RULES-NOT-RUN`, cùng tuyến nhận dạng, phiên bản dùng và hai tầng Pháp. Không so thứ tự, số lần lặp cùng mã, câu thông báo, vị trí hoặc mọi INFO.
- Kết luận ở đây là không có lỗi chặn. Một lỗi kỹ thuật cũng chặn. Không kiểm tra PDF/A, XMP, trích xuất tệp đính kèm, mạng Peppol, kết quả hiển thị hay thao tác lưu. Java còn kiểm tra vỏ PDF ở `FacturxValidationSupport.java:49–92`. Các đường Java viết ngắn bên dưới tính từ `facturx-core/src/main/java/com/facturxutils/core/`.

## Những ca khác nhau

Các dòng sau áp dụng cho cả hai JAR, trừ nhóm chỉ có ở desktop. Tên ca cũng là tên tệp dưới `target/rule-parity/` khi chạy lại, thêm đuôi `.xml`. Bài thử `java_verdicts` kiểm tra từng dòng, kể cả các ca sai hiện tại.

| Ca | Java | Rust | Điểm cần kiểm tra |
|---|---|---|---|
| `precision` | Bác với `PEPPOL-EN16931-R120` | Hợp lệ, không có mã lỗi | `crates/fakt-xpath/src/value.rs:387–413`, `eval.rs:708–715` |
| `profile-nbsp` | FATAL `VESID-NOT-DETERMINED` | Chọn Peppol Invoice 2026.5 và cho qua | `port-java-to-rust/helger-ddd/src/lib.rs:247–253` |
| `nil-1`, `nil-false`, `nil-bad` | `XSD` và `RULES-NOT-RUN` | Đều hợp lệ | `crates/fakt-xsd/src/validate.rs:143–151,232–234` |
| `unknown-attr` | `XSD` và `RULES-NOT-RUN` | Hợp lệ | Cùng tệp, dòng 160 và 232 |
| `type` | `XSD` và `RULES-NOT-RUN` | Hợp lệ | Cùng tệp, dòng 132–142 |
| `bis-huge` | ERROR `PEPPOL-EN16931-R120` | FATAL `PHIVE-ERROR` | `crates/fakt-xpath/src/value.rs:336–346,413`, `crates/fakt-core/src/validate.rs:275–282` |
| `xr-huge` | ERROR `BR-DE-8`, `BR-DE-9` và WARNING `BR-DE-TMP-32`, `PEPPOL-EN16931-R120` | Chỉ còn FATAL `PHIVE-ERROR` | Cùng đường lỗi chuyển kiểu |
| `iban-nbsp` | Có thêm WARNING `DE-R-019` | Thiếu cảnh báo này, hai bên cùng có `DE-R-008`, `DE-R-009` | `crates/fakt-xpath/src/functions.rs:131–173,365–374` |
| `peppol-post` | Dùng 2026.5 | Dùng 2026.11, cả hai hợp lệ | `FacturxValidationRegistrySupport.java:70`, `crates/fakt-core/src/registry.rs:86–95` |

**Số tiền.** Trong `external/schematron/openpeppol/2026.5/xslt/PEPPOL-EN16931-UBL.xslt`, R120 dùng `u:slack` với biên 0,02. Số lượng 1, số tiền dòng 100,00. Hai bên cùng nhận đơn giá `100.02` và bác `100.02001`. Với `100.0200000000000000000000000000000001`, Java vẫn thấy phần vượt biên. Rust thử `Decimal::from_str_exact` rồi cho phép `Decimal::from_str` làm tròn, mất phần vượt biên. Với số nguyên 42 chữ số trong hai ca `huge`, Rust báo không ép được `priceAmount` sang Decimal. Cả tập kết quả bị thay bằng lỗi kỹ thuật.

**Khoảng trắng.** U+00A0 ở cuối `CustomizationID` bị `trim()` của Rust bỏ đi. Java không nhận dạng được hồ sơ này. Đối chứng với dấu cách ASCII cho cùng kết quả. Ở IBAN Đức, biểu thức `replace` của DE-R-019 dùng `\s`. Rust chuyển nguyên ký hiệu này cho regex Unicode nên xóa cả U+00A0. Java vẫn cảnh báo. Các ca IBAN chuẩn, có dấu cách ASCII và sai chữ số kiểm tra đều khớp.

**XSD.** Cả năm ca thay thuộc tính trên `cbc:ID` của hóa đơn EN UBL hợp lệ. Java cấm sự có mặt của `xsi:nil` trên phần tử không nillable, kể cả giá trị `false`. Rust chỉ xử lý chuỗi `true` rồi bỏ qua thuộc tính thuộc namespace XSI. Do đó `1`, `false`, `maybe` và `xsi:bogus="x"` lọt qua. Ca đối chứng `nil-true` bị cả hai bác. Với `xsi:type="cbc:NameType"`, Java báo `cvc-elt.4.3` vì kiểu không dẫn xuất hợp lệ từ `IDType`. Rust thay kiểu khi tìm thấy tên mà không kiểm tra quan hệ dẫn xuất.

### Năm ca chỉ khác thêm khi lấy desktop làm chuẩn

Desktop trả FATAL `RULE-SET-VERSION-UNAVAILABLE` cho cả năm. Rust và CLI chạy phiên bản được yêu cầu. Đây là khác biệt đóng gói và chính sách cho chọn phiên bản tại `facturx-desktop/pom.xml:197–209`, `FacturxValidationRegistrySupport.java:105–121` và `crates/fakt-core/src/registry.rs:72–74`.

| Ca | Kết quả Rust và CLI |
|---|---|
| `en-retired-clean` | EN CII 1.3.6 hợp lệ. Đây là ca thứ tám khác kết luận với desktop. |
| `en-retired-endpoint` | EN CII 1.3.6 báo `BR-CL-25`. |
| `en-retired` | EN CII 1.3.6 báo `BR-08`, `BR-09`, `BR-10`, `BR-11`, `BR-16`, `BR-CO-15`, `BR-CO-26`. |
| `fx-retired` | Factur-X Extended 1.0.5 trả mã chung `invalid` vì phát hiện không có ID. |
| `fr-old` | France CTC 1.4 báo `BR-FR-05_BT-22_AAB`, `BR-FR-05_BT-22_PMD`, `BR-FR-05_BT-22_PMT`, `BR-FR-08_BT-23`, `BR-FR-12_BT-49` và cảnh báo `PEPPOL-EN16931-R008`. |

## Đối chiếu từng tệp và từng bước kiểm tra

[files.tsv](tools/rule-parity/files.tsv) liệt kê từng đường dẫn, JAR Maven, SHA-256 và kết quả cho CLI, desktop, Rust sau giải nén và văn bản. `=` nghĩa là trùng SHA-256 của Maven, `-` là thiếu, `= after LF` là trùng sau chuẩn hóa xuống dòng. [versions.tsv](tools/rule-parity/versions.tsv) ghi tọa độ Maven và hash bốn POM. [registry.tsv](tools/rule-parity/registry.tsv) ghi từng phiên bản bộ luật (VES), thứ tự thực thi, ngày bắt đầu, cờ deprecated, dừng khi lỗi, XSD phụ thuộc, XPath điều kiện, namespace và mức ghi đè. Cột cuối ghi trực tiếp dữ liệu Rust nếu khác.

Em đọc `pom.properties` từ JAR CLI, mở JAR đúng tọa độ dưới `C:\Users\ducle\.m2\repository`, gọi `VesRegistries.create()`, yêu cầu từng provider tạo schema và lấy nguồn từ grammar pool của Xerces. Với XSLT em lấy đường dẫn do executor trả về và lần theo tham chiếu tĩnh `document()` hoặc `doc()` trong JAR. Không phát hiện `xsl:include/import` trên các stylesheet đã chọn. Em giải nén độc lập 66 khối Zstandard, cắt theo offset và độ dài của `generated.rs`, rồi băm byte. Phương pháp không chứng minh được các URI dựng động bất kỳ.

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
- `xtask/src/rules_pack.rs:43–68,88–131,195–229,334–378` tái tạo bảng Rust từ metadata, suy ra phụ thuộc XSD, trích mức và điều kiện, đóng gói nguyên byte. `helger-phive-rules/src/lib.rs:176` bỏ BOM và có thể thay byte UTF-8 lỗi. Không thấy thay đổi hash văn bản trên 554 tệp này. Sai lệch đáng kể nằm ở metadata bị mất và khi thực thi.

### Phiên bản mới sẽ được phát hiện thế nào

Việc cập nhật Maven hoặc thay JAR Java không tự đổi tài nguyên Rust. `xtask/src/main.rs:12–18` đọc bản kê cục bộ hoặc chạy đóng gói khi được gọi. Em không thấy bước CI tự lấy bộ luật Java mới để so. Bài thử Rust dùng kết quả Java đã cố định nên một thay đổi chỉ ở Java có thể không bị phát hiện. Chạy `audit.mjs --hashes` sẽ phát hiện thay đổi POM, tọa độ, danh mục hoặc hash. Phép so toàn bộ còn kiểm tra registry và chạy lại Java. Nếu đổi tên JAR phiên bản, công cụ hiện ghim 2.4.9 sẽ cần cập nhật đường dẫn và kiểm tra lại bản chuẩn. JAR cũ còn trên đĩa không chứng minh được hành vi của bản mới. Không dùng `--record` để kiểm tra thông thường vì tùy chọn đó ghi lại dữ liệu chuẩn.

## Nhận dạng, phiên bản, tầng và mức lỗi

1. Hai bên đọc XML, nhận dạng qua DDD, ưu tiên Flux 1/10 rồi Factur-X/ZUGFeRD, sau đó dùng VESID DDD hoặc tuyến dự phòng France Extended/CDAR. Xem `FacturxDocumentIdentitySupport.java:81–121,308–400` và `crates/fakt-core/src/identity.rs:97–117,243–323`. Không có tuyến thì báo lỗi chặn. `profile-nbsp` cho thấy cùng dữ liệu DDD chưa đủ để bảo đảm cùng tuyến.
2. Peppol Billing UBL dùng CustomizationID và `latest-active`. Ca mặc định chọn 2026.5, chạy XSD UBL 2.1, CEN và Peppol. EN thuần dùng `latest`, chọn 1.3.17 cho UBL Invoice, CreditNote và CII D16B. XRechnung 3.0 được DDD ánh xạ cụ thể sang 3.0.2, chạy EN 1.3.16 rồi XRechnung. Có 36 bước ghi đè mức theo ID. Ví dụ `xr-unit` có `BR-CL-23` mức WARNING.
3. CII có guideline rõ Factur-X hoặc ZUGFeRD được chọn theo nhóm và hồ sơ. CII chỉ có EN 16931 đi tuyến EN trong bộ thử XML này. Với PDF, metadata hybrid còn có thể ảnh hưởng đến lựa chọn. Extended dùng 1.0.9-2-ph1 hoặc 2.5.2-ph1, hai mã cùng trỏ tới một cặp XSD/XSLT. Ngày 04/01/2027 chuyển sang 1.10 và 2.6. Ca `fx-before`, `fx-next`, `zf-next`, `fx-explicit` xác nhận mốc và quyền chọn trước ngày có hiệu lực.
4. Với tuyến chọn theo ngày, hai bên sắp phiên bản giảm dần, lấy bản đầu tiên đã bắt đầu, hoặc bản cũ nhất khi chưa bản nào bắt đầu. Không dùng ngày phát hành hóa đơn. Java dùng `LocalDate.now()` theo múi giờ máy hoặc `peppolutils.referenceDate` tại `internal/VesRegistries.java:76–111`. Rust dùng UTC hoặc `FAKT_UTILS_REFERENCE_DATE` tại `registry.rs:19–33,55–64`. Tại Việt Nam có thể lệch từ 00:00 đến trước 07:00 ngày chuyển bản. Rust chỉ kiểm tra ngày 1–31 và tháng 1–12 cho biến môi trường. Java phân tích ngày ISO đầy đủ.
5. Riêng `latest-active`, Java gọi `getOfID` trước khi xét bí danh. Kiểm tra bytecode phive bằng `javap -p -c` cho thấy lời gọi này truyền thời điểm null, sau đó lấy `PDTFactory.getCurrentOffsetDateTime()`. Rust dùng ngày tham chiếu và lọc deprecated cùng ngày bắt đầu. Bởi vậy khi giả lập 22/02/2027 vào ngày chạy thật 24/12/2026, Java còn dùng 2026.5 và Rust chọn 2026.11. Đây là khác biệt khi giả lập, chưa chứng minh hai máy cùng sai khác vào chính ngày đó. Chạy lại Java sau ngày đổi bản có thể làm chuẩn Peppol thay đổi.
6. Hồ sơ France CTC chọn phiên bản cho tầng Pháp, giữ tuyến tuân thủ ở tầng đầu và có dự phòng EN cho CIUS Pháp. Với hai tập khác nhau, tầng sau chỉ giữ luật `BR-FR-Flux2` hoặc `BR-FR-CDV` và tránh lặp lỗi XSD. Extended, Factur-X Extended và CDAR có thể chạy một tập ghép rồi tách tầng. Phiên bản Pháp cũ có thể dùng CII thay hồ sơ Factur-X riêng. CDAR dùng `fr.ctc:cdar:1.4-04` ở cả hai chế độ nhưng lỗi từ PHIVE chuyển sang FR_CTC. Flux 1 và 10 chạy một tập riêng trước nhánh này. Xem `FacturxValidationSupport.java:173–211,280–357,400–449` và `validate.rs:105–136,182–253,285–335`.
7. 375 bước XSD dừng tập khi lỗi, 506 bước XSLT không đặt cờ dừng. Lỗi XSD kèm INFO `RULES-NOT-RUN` khi có bước bị bỏ qua. Java dùng `isError()` rồi `isFailure()`. Rust ánh xạ phive Error/FatalError thành ERROR, Info/Warn thành WARNING, Success thành INFO. Chỉ ERROR và FATAL chặn. Xem `ValidationIssue.java:24–34`, `FacturxValidationSupport.java:478–486`, `crates/fakt-core/src/validate.rs:339–345` và `lib.rs:49–52`. Ca `fx-base` hợp lệ dù có WARNING `PEPPOL-EN16931-R008`.

## Rủi ro của máy thực thi

[rule_parity_engine.rs](crates/fakt-core/tests/rule_parity_engine.rs) có ba bài thử đang thất bại. Hai bài cuối cố ý đưa lỗi vào bộ máy, chưa quan sát được hai lỗi này làm sai kết luận trên hóa đơn trong tập thử.

- `every_registered_program_loads` thử 314 điểm vào khác nhau. Nạp được 247/247 XSLT và 66/67 XSD chính. `BusinessScope.xsd` tham chiếu `ScopeAttributes` trước khai báo. Xerces tạo schema được. Rust tra ngay khi đọc tại `crates/fakt-xsd/src/model.rs:220–254,402–405` và báo `unknown group ScopeAttributes`.
- 839/881 bước khớp các trường so sánh. 42 bước còn lại thuộc 10 VES phong bì SBDH, gồm 20 XSD và 22 XSLT. Java bọc executor bằng `ValidationExecutorPartial` để chọn header, Invoice hoặc CreditNote. Rust mất XPath chọn phần đó tại `xtask/src/rules_pack.rs:51–56` và đưa cả tài liệu vào `port-java-to-rust/helger-phive/src/ves.rs:84–119`. Đây là lỗi cấu trúc độc lập với lỗi nạp XSD. Chưa xác nhận tuyến DDD thông thường sẽ chọn các VES này.
- `broken_precondition_must_not_mean_ignored` đưa XPath sai cú pháp vào điều kiện. `ves.rs:108–112,161–169` biến lỗi hoặc lỗi đánh giá boolean thành false và trả Ignored rỗng. Tám điều kiện thực trong registry khớp cả biểu thức lẫn namespace. Chưa thấy bằng chứng chúng lỗi trong tập thử.
- `unimplemented_pattern_function_must_not_hide_a_check` dùng biểu thức hợp lệ `exists(insert-before((),1,1))` trong mẫu khớp. Đối chứng `true()` sinh một phát hiện, mẫu có hàm chưa hỗ trợ sinh 0. `helger-phive/src/schematron.rs:551–571,899–913` chỉ nhận `Ok(true)` hoặc dùng `.ok()`. DDD cũng có `.ok()?` tại `helger-ddd/src/lib.rs:263`. Ngược lại, lỗi trong thân kiểm tra tại `schematron.rs:617–645` thường truyền lên và chặn, như hai ca số lớn.
- `crates/fakt-xpath/src/functions.rs:38–51,545,581,616` giới hạn constructor, mẫu format-integer và không hỗ trợ một số hàm như remove, lang, id, idref, collection. So chuỗi dùng thứ tự Rust, `distinct-values` chấp nhận đối số collation thứ hai nhưng không dùng, `contains` chỉ nhận hai đối số. Ngày thiếu múi giờ được coi là UTC. Số nguyên là i128, số thập phân hữu hạn, phép trộn với double có thể mất chính xác. Xem `functions.rs:269–281,487–500`, `value.rs:180–182,215,413–438`. XSD chấp nhận mọi chuỗi anyURI, kiểm tra rất sơ lược gMonth/gMonthDay/gDay và dùng regex Rust cho pattern trong `crates/fakt-xsd/src/datatypes.rs:167,219,445`. Đây là giới hạn tĩnh, chưa có kết luận sai cụ thể cho từng giới hạn. Nạp stylesheet thành công không bảo đảm mọi nhánh đều chạy đúng.

## Độ phủ theo chiều phát hiện vi phạm

[coverage.tsv](tools/rule-parity/coverage.tsv) có **đủ 365 VES**, gồm danh sách ID lỗi, cảnh báo và số ID thấy lại ở Rust cùng mức ít nhất một lần. Có 30 VES được chọn, 22 VES sinh ít nhất một ID lỗi nghiệp vụ. 335 VES chưa được chọn. Em gán phát hiện Java CLI cho VES theo chính đường dẫn XSLT trả về. Không tính XSD, mã kỹ thuật, `invalid` hay `valid` vào số ID. Một luật tái sử dụng được tính một lần trong mỗi VES.

| VES tiêu biểu | ID lỗi Java | ID cảnh báo Java | ID tĩnh trong XSLT |
|---|---:|---:|---:|
| Peppol Invoice 2026.5 | 51 | 3 | 1.144 |
| Peppol CreditNote 2026.5 | 28 | 0 | 1.144 |
| EN UBL Invoice / CreditNote 1.3.17 | 29 / 24 | 0 / 0 | 982 mỗi loại |
| EN CII 1.3.17 | 28 | 0 | 810 |
| XRechnung UBL Invoice / CreditNote 3.0.2 | 33 / 26 | 4 / 3 | 1.056 mỗi loại |
| XRechnung CII 3.0.2 | 35 | 3 | 880 |
| Factur-X Extended 1.0.9-2-ph1 / ZUGFeRD Extended 2.5.2-ph1 | 20 / 20 | 1 / 1 | 943 mỗi loại |
| Factur-X Minimum / Basic WL / Basic 1.0.9-2 | 4 / 6 / 6 | 0 / 0 / 1 | 55 / 278 / 385 |
| France CTC UBL Invoice / CreditNote 1.4-04 | 24 / 5 | 0 / 0 | 1.154 mỗi loại |
| France CTC CII 1.4-04 | 20 | 0 | 977 |
| France CTC Factur-X Extended 1.4-04 | 5 | 1 | 1.114 |
| CDAR 1.4-04 | 5 | 0 | 43 |

Cột cuối đếm ID tĩnh phân biệt trong các phần tử SVRL failed-assert và successful-report bằng mẫu văn bản trên XSLT đã đối chiếu hash. Có thể gồm luật thừa kế bị lọc hoặc dùng chung cho nhiều loại tài liệu. Không đếm được ID dựng động hay chỉ viết trong thông báo. Vì thế đây là số tham khảo, không phải tỷ lệ bao phủ mọi nhánh. Ví dụ Flux 10 có mã nằm trong văn bản dù ID tĩnh đếm được bằng 0. Việc đã từng thấy R120 ở một ca khác không loại trừ bỏ sót R120 ở `precision`.

## Chạy lại từ thư mục Rust

PowerShell, JDK 25, Node 26.13.0 và cache Cargo sẵn có. Tất cả lệnh chỉ tạo sản phẩm chạy trong `target` khi dùng như dưới đây.

```powershell
$bin = 'C:\Users\ducle\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin'
$env:Path = "$bin;$env:JAVA_HOME\bin;$env:Path"
node tools/rule-parity/audit.mjs --hashes
node tools/rule-parity/audit.mjs
& "$bin\cargo.exe" --offline test -p fakt-core --test rule_parity_java -- --nocapture
& "$bin\cargo.exe" --offline test -p fakt-core --test rule_parity_engine -- --nocapture
```

Em đã chạy lại các lệnh này. Kiểm tra hash trả 0. So toàn bộ trả 1 do khác biệt registry và kết quả. Hai lệnh Cargo trả 101 với 27 dòng so sánh khác nhau giữa hai JAR và Rust (11 CLI, 16 desktop) và ba bài thử máy thực thi thất bại. Bài `export_inputs` được đánh dấu ignored để chỉ xuất XML khi công cụ yêu cầu. Nhật ký Java có đường dẫn luật và nội dung lỗi nằm trong `target/rule-parity/messages.tsv` và `desktop-messages.tsv`. Công cụ chạy lại không sửa dữ liệu chuẩn nếu không có `--record`.
