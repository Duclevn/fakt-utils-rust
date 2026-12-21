package com.facturxutils.cli;
// For each PDF: copy it to <work>/<name>.pdf, extract its XML to <work>/<name>.xml, save that XML
// back with the CLI's save command, then validate the saved PDF.
// Writes <out>/<name>.save.json and <out>/<name>.validate.json.
import java.io.*; import java.nio.file.*;
public class SaveBatch { public static void main(String[] a) throws Exception {
  Path work = Path.of(a[0]); Path out = Path.of(a[1]); Files.createDirectories(work); Files.createDirectories(out);
  for (int i = 2; i < a.length; i++) {
    String name = a[i].replaceAll("^.*?/corpus/", "").replace("/", "__");
    Path pdf = work.resolve(name); Path xml = work.resolve(name + ".xml");
    Files.copy(Path.of(a[i]), pdf, StandardCopyOption.REPLACE_EXISTING);
    Files.deleteIfExists(xml);
    run(new String[]{"extract", pdf.toString(), xml.toString()});
    Files.write(out.resolve(name + ".save.json"), run(new String[]{"save", pdf.toString(), xml.toString()}));
    Files.write(out.resolve(name + ".validate.json"), run(new String[]{"validate", pdf.toString()}));
  }
}
static byte[] run(String[] args) throws Exception {
  var bo = new ByteArrayOutputStream(); var ps = new PrintStream(bo, true, "UTF-8");
  FacturxCli.run(args, ps, ps); ps.flush(); return bo.toByteArray();
}}
