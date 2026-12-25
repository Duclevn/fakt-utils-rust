// Saves the invoice EDIT.xml into a copy of every PDF of a folder, as the reference application does it,
// and says what came of it. `cargo run --release -p fakt-core --example saves` does the same in Rust.
//
//   java -cp fakt-utils-cli.jar Saves.java FOLDER EDIT.xml SAVED_FOLDER OUTPUT.tsv
import com.facturxutils.core.*;
import java.nio.file.*;
import java.util.*;

class Saves {
    public static void main(String... args) throws Exception {
        var service = new FacturxService();
        byte[] edited = Files.readAllBytes(Path.of(args[1]));
        Path saved = Files.createDirectories(Path.of(args[2]));
        List<String> lines = new ArrayList<>();
        List<Path> files;
        try (var all = Files.list(Path.of(args[0]))) {
            files = all.filter(p -> p.toString().endsWith(".pdf")).sorted().toList();
        }
        for (Path file : files) {
            Path copy = saved.resolve(file.getFileName());
            Files.copy(file, copy, StandardCopyOption.REPLACE_EXISTING);
            String answer;
            try {
                service.overwritePdf(copy, edited);
                answer = "saved";
            } catch (FacturxException e) {
                Files.delete(copy);
                answer = "refused\t" + e.getCode();
            } catch (Exception | StackOverflowError e) {
                Files.delete(copy);
                answer = "exception\t" + e;
            }
            lines.add(file.getFileName() + "\t" + answer);
        }
        Files.writeString(Path.of(args[3]), String.join("\n", lines) + "\n");
        System.exit(0);
    }
}
