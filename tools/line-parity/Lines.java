package com.facturxutils.desktop;

import com.facturxutils.core.*;
import com.facturxutils.core.internal.XmlSupport;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;

/**
 * The lines Java v2.4.9 gives findings, for tools/line-parity/audit.mjs.
 * open IN OUT: the text Java's editor shows of every file of IN (it writes XML anew when it opens a file).
 * lines DIR TSV: the line of each finding of TSV (file, layer, severity, code, message, location) in DIR's texts.
 */
public final class Lines {
    public static void main(String[] a) throws Exception {
        var out = new PrintStream(new FileOutputStream(FileDescriptor.out), false, StandardCharsets.UTF_8);
        if (a[0].equals("open")) {
            Files.createDirectories(Path.of(a[2]));
            try (var files = Files.list(Path.of(a[1]))) {
                for (Path p : files.filter(f -> f.toString().endsWith(".xml")).sorted().toList()) {
                    try {
                        var document = XmlSupport.parse(Files.readAllBytes(p));
                        Files.writeString(Path.of(a[2]).resolve(p.getFileName()), XmlSupport.serializeAsIs(document));
                    } catch (FacturxException e) {
                        // Java cannot open it either.
                    }
                }
            }
            return;
        }
        String last = "";
        ValidationLocations places = null;
        for (String line : Files.readAllLines(Path.of(a[2]))) {
            String[] f = line.split("\t", -1);
            if (!f[0].equals(last)) {
                last = f[0];
                places = new ValidationLocations(Files.readString(Path.of(a[1], last)));
            }
            var issue = new ValidationIssue(Severity.valueOf(f[2]), ValidationLayer.valueOf(f[1]), f[3],
                f[4].replace("\\t", "\t").replace("\\n", "\n").replace("\\r", "\r"), f[5]);
            out.println(places.line(issue));
        }
        out.flush();
    }
}
