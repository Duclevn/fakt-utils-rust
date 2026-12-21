import org.verapdf.model.ModelHelper;
public class Links { public static void main(String[] a) {
  for (String t : a) System.out.println(t + " super=" + ModelHelper.getListOfSuperNames(t) + " links=" + ModelHelper.getListOfLinks(t));
}}
