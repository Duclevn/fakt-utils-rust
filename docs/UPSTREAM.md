# Theo kịp các thư viện Java

Phần lớn logic của app được chuyển từ thư viện Java của Philip Helger và vài thư viện khác (veraPDF, Mustang, zxing…). Mỗi khi một thư viện ra bản mới, làm theo các bước dưới đây. Mọi việc đi qua một công cụ:

```
node tools/upstream/upstream.mjs <lệnh>
```

Cần có Node 24, JDK 25 (đặt `JAVA_HOME`), git, Python 3 và mã nguồn app Java ở `../Fakt-utils-release` (hoặc đặt `PARITY_JAVA`). Công cụ làm việc trong `target/upstream`. Chỉ lệnh `data` (không kèm `--check`) và `verify --record` sửa tệp của dự án.

## Hai tệp cần biết

- [UPSTREAM.toml](../port-java-to-rust/UPSTREAM.toml) ghi thư viện nào, bản nào, và phần Rust tương ứng nằm ở đâu. Mỗi thư viện thuộc một hoặc nhiều loại:

  | Loại | Nghĩa | Khi có bản mới |
  |---|---|---|
  | `data` | Tệp hoặc bảng lấy nguyên từ Java (bộ luật, danh mục mã, bảng của veraPDF) | Máy tự tạo lại |
  | `code` | Logic chuyển tay sang Rust | Đọc phần thay đổi rồi sửa Rust |
  | `engine` | Rust dùng bộ máy riêng theo cùng chuẩn (Saxon, Xerces, PDFBox, JAXB) | Không phải chuyển gì, chỉ chạy lại các phép so |

- [classes.tsv](../port-java-to-rust/classes.tsv) ghi mỗi lớp Java tương ứng tệp Rust nào, hoặc vì sao không chuyển.

## Các bước

**1. Xem có gì mới.**

```
node tools/upstream/upstream.mjs status
```

Dòng có `hold` là bản mới cố ý chưa lấy, kèm lý do.

**2. Xem thay đổi trong mã Java** (chỉ với loại `code`).

```
node tools/upstream/upstream.mjs diff kaltblut
```

Lệnh tải mã nguồn hai bản, ghi phần khác vào `target/upstream/<tên>-<cũ>-<mới>.diff`, rồi liệt kê từng lớp đã đổi cùng tệp Rust cần xem. Lớp mới chưa có trong `classes.tsv` được nêu riêng.

**3. Dựng app Java với bản mới**, để có chuẩn mà so.

```
node tools/upstream/upstream.mjs java phive-rules=5.1.5
```

App Java được sao vào `target/upstream`, thư mục gốc không bị động tới. Sau lệnh này, công cụ báo các thư viện khác đi kèm cũng đổi bản.

**4. Sửa phiên bản trong `UPSTREAM.toml`**, kể cả các thư viện đi kèm mà bước 3 vừa báo.

**5. Tạo lại dữ liệu.**

```
node tools/upstream/upstream.mjs data
```

**6. Sửa mã Rust** theo danh sách của bước 2, rồi bổ sung lớp mới vào `classes.tsv`. Kiểm bằng `node tools/upstream/upstream.mjs classes`.

**7. So lại với Java.**

```
node tools/upstream/upstream.mjs verify
```

Lệnh này kiểm dữ liệu, rồi chạy mọi phép so với Java. Nó báo khi Java mới trả lời khác câu trả lời đã ghi. Xem các khác biệt đó, thấy hợp lý thì ghi lại làm chuẩn mới bằng `verify --record`, rồi chạy `cargo test --workspace`: ca nào Rust chưa theo kịp Java sẽ hỏng.

**8. So rộng hơn** khi thay đổi lớn. Các lệnh này chạy lâu, chỉ dùng 2 nhân CPU:

```
node tools/rule-parity/mutations.mjs <thư mục hóa đơn>
node tools/rule-parity/mutations.mjs <thư mục hóa đơn> --convert
```

Chúng làm hỏng hóa đơn thật theo hàng nghìn cách rồi hỏi cả Java lẫn Rust. Với PDF, xem [verapdf/README.md](../port-java-to-rust/verapdf/README.md).

Nguyên tắc: **Rust không được chấp nhận hóa đơn mà Java từ chối.** Còn khác biệt kiểu đó thì chưa phát hành.

## App Java ra bản mới

Đổi `version` và `tag` của `[java-app]`, xem thay đổi bằng `git diff` giữa hai tag trong kho Java, rồi làm từ bước 3 (`java` không kèm tên thư viện).

## Slint

Giao diện dùng Slint. Bộ vẽ của nó có một bản sửa trong `vendor/` để chữ nét như ClearType; cách nâng bản nằm trong
[vendor/README.md](../vendor/README.md).
