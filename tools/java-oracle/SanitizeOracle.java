package com.facturxutils.core;

import java.io.File;
import org.apache.pdfbox.Loader;
import org.apache.pdfbox.pdmodel.PDDocument;

public final class SanitizeOracle {
    public static void main(String[] a) throws Exception {
        var in = new java.io.BufferedReader(new java.io.InputStreamReader(System.in, java.nio.charset.StandardCharsets.UTF_8));
        String line;
        while ((line = in.readLine()) != null) {
            String[] p = line.split("\t");
            try (PDDocument d = Loader.loadPDF(new File(p[0]))) {
                FacturxPdfRepairSupport.sanitizePdfForReembedding(d);
                d.save(new File(p[1]));
            } catch (Exception e) {
                System.err.println(p[0] + ": " + e);
            }
        }
    }
}
