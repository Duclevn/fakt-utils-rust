package com.facturxutils.cli;
// Runs a Java CLI command (-Dcmd=validate, the default, or inspect) on many files in one JVM:
// Batch <outdir> <file>...
// One JSON file per input, named after its path below "corpus/".
import java.io.*; import java.nio.file.*;
public class Batch { public static void main(String[] a) throws Exception {
  Path out = Path.of(a[0]); Files.createDirectories(out);
  for (int i = 1; i < a.length; i++) {
    Path f = Path.of(a[i]); String name = a[i].replaceAll("^.*?/corpus/", "").replace("/", "__") + ".json";
    var bo = new ByteArrayOutputStream(); var ps = new PrintStream(bo, true, "UTF-8");
    int rc = FacturxCli.run(new String[]{System.getProperty("cmd", "validate"), a[i]}, ps, ps);
    ps.flush(); Files.write(out.resolve(name), bo.toByteArray());
  }
}}
