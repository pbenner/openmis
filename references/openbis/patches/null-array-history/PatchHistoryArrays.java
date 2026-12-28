import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Objects;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Replaces one private method; all other class members come from the original. */
public final class PatchHistoryArrays {
    private static final String METHOD = "convertToArray";
    private static final String DESCRIPTOR =
        "(Ljava/sql/Array;Ljava/util/function/Function;Ljava/util/function/IntFunction;)[Ljava/lang/Object;";

    public static void main(String[] args) throws Exception {
        if (args.length != 3) throw new IllegalArgumentException("original donor output required");
        ClassReader original = new ClassReader(Files.readAllBytes(Path.of(args[0])));
        ClassReader donor = new ClassReader(Files.readAllBytes(Path.of(args[1])));
        if (!original.getClassName().equals(donor.getClassName())) {
            throw new IllegalArgumentException("Donor class identity differs");
        }
        ClassWriter writer = new ClassWriter(original, 0);
        int[] replaced = {0, 0};
        original.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            private int access;
            private String signature;
            private String[] exceptions;

            @Override
            public MethodVisitor visitMethod(int flags, String name, String descriptor,
                    String genericSignature, String[] thrown) {
                if (!name.equals(METHOD)) {
                    return super.visitMethod(flags, name, descriptor, genericSignature, thrown);
                }
                if (!descriptor.equals(DESCRIPTOR) || flags != Opcodes.ACC_PRIVATE) {
                    throw new IllegalArgumentException("Unexpected original method signature");
                }
                replaced[0]++;
                access = flags;
                signature = genericSignature;
                exceptions = thrown;
                return null;
            }

            @Override
            public void visitEnd() {
                if (replaced[0] != 1) throw new IllegalStateException("Expected exactly one method");
                donor.accept(new ClassVisitor(Opcodes.ASM9) {
                    @Override
                    public MethodVisitor visitMethod(int flags, String name, String descriptor,
                            String genericSignature, String[] thrown) {
                        if (!name.equals(METHOD)) return null;
                        if (!descriptor.equals(DESCRIPTOR) || flags != access
                                || !Objects.equals(signature, genericSignature)
                                || !Arrays.equals(exceptions, thrown)) {
                            throw new IllegalArgumentException("Donor changes the method contract");
                        }
                        replaced[1]++;
                        return writer.visitMethod(access, name, descriptor, signature, exceptions);
                    }
                }, 0);
                super.visitEnd();
            }
        }, 0);
        if (replaced[0] != 1 || replaced[1] != 1) {
            throw new IllegalStateException("Unexpected patch coverage");
        }
        Files.write(Path.of(args[2]), writer.toByteArray());
        System.out.println("Replaced exactly one private history-array conversion method.");
    }
}
