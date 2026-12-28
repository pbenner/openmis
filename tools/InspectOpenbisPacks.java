/* Reference-only reader for the pinned openBIS IzPack distribution, not application code.
 * Run with the verified installer JAR on the classpath. Payloads are stored by index,
 * never by an installer-supplied path. No installer actions or service scripts run.
 */
import com.izforge.izpack.api.data.Info;
import com.izforge.izpack.api.data.PackFile;
import java.io.BufferedInputStream;
import java.io.InputStream;
import java.io.ObjectInputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.HexFormat;
import java.util.zip.ZipFile;

public final class InspectOpenbisPacks {
    private static String encoded(String value) {
        return Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8));
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 3) {
            throw new IllegalArgumentException("Expected installer.jar expected-sha256 new-output-directory");
        }
        Path jar = Path.of(args[0]);
        Path output = Path.of(args[2]);
        MessageDigest checksum = MessageDigest.getInstance("SHA-256");
        try (InputStream input = Files.newInputStream(jar)) {
            byte[] buffer = new byte[1024 * 1024];
            for (int count; (count = input.read(buffer)) != -1;) checksum.update(buffer, 0, count);
        }
        if (!HexFormat.of().formatHex(checksum.digest()).equals(args[1])) {
            throw new IllegalArgumentException("Installer checksum mismatch");
        }
        Files.createDirectory(output); // An existing destination is never overwritten.
        try (ZipFile archive = new ZipFile(jar.toFile())) {
            Info info;
            try (ObjectInputStream input = new ObjectInputStream(
                    archive.getInputStream(archive.getEntry("resources/info")))) {
                info = (Info) input.readObject();
            }
            String decoder = info.getPackDecoderClassName();
            System.err.println("Pack decoder: " + decoder);
            var packs = archive.stream()
                    .filter(entry -> entry.getName().startsWith("resources/packs/pack-")).toList();
            int packIndex = 0;
            for (var pack : packs) {
                Path packDirectory = Files.createDirectory(output.resolve("pack-" + packIndex++));
                InputStream raw = new BufferedInputStream(archive.getInputStream(pack));
                InputStream decoded = decoder == null ? raw : (InputStream) Class.forName(decoder)
                        .getConstructor(InputStream.class).newInstance(raw);
                try (ObjectInputStream input = new ObjectInputStream(decoded)) {
                    int count = input.readInt();
                    if (count < 0) throw new IllegalArgumentException("Negative pack member count");
                    for (int index = 0; index < count; index++) {
                        PackFile member = (PackFile) input.readObject();
                        if (member.isDirectory()) continue;
                        if (member.isPack200Jar() || member.length() < 0) {
                            throw new IllegalArgumentException("Unsupported packed file: " + member.getTargetPath());
                        }
                        Path blob = packDirectory.resolve(String.format("%06d.bin", index));
                        MessageDigest digest = MessageDigest.getInstance("SHA-256");
                        long remaining = member.length();
                        try (OutputStream target = Files.newOutputStream(blob, StandardOpenOption.CREATE_NEW)) {
                            byte[] buffer = new byte[1024 * 1024];
                            while (remaining > 0) {
                                int read = input.read(buffer, 0, (int) Math.min(remaining, buffer.length));
                                if (read < 0) throw new IllegalArgumentException("Truncated pack member");
                                target.write(buffer, 0, read);
                                digest.update(buffer, 0, read);
                                remaining -= read;
                            }
                        }
                        System.out.println(encoded(pack.getName()) + "\t" + index + "\t"
                                + encoded(member.getTargetPath()) + "\t" + member.length() + "\t"
                                + HexFormat.of().formatHex(digest.digest()) + "\t"
                                + encoded(output.relativize(blob).toString()));
                    }
                    System.err.println(pack.getName() + ": inspected " + count + " entries");
                }
            }
        }
    }
}
