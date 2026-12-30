package dev.rugen.android;

import android.Manifest;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Environment;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.nio.charset.StandardCharsets;

/**
 * Where the player's content lives: the Wugen folder of the shared storage
 * once the player allowed it, else the app's own folder (which Android hides
 * from most file managers and deletes with the app).
 */
final class Storage {
    private static final String[] FOLDERS = {"chars", "stages", "stages3d", "music", "themes", "data", "replays"};

    private Storage() {}

    static boolean allowed(Context c) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return Environment.isExternalStorageManager();
        }
        return c.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED;
    }

    static File shared() {
        return new File(Environment.getExternalStorageDirectory(), "Wugen");
    }

    private static File own(Context c) {
        File f = c.getExternalFilesDir(null);
        return f != null ? f : c.getFilesDir();
    }

    /** The folder the game uses now, with its sub-folders made. */
    static File root(Context c) {
        File shared = shared();
        if (allowed(c) && create(c, shared)) {
            return shared;
        }
        File own = own(c);
        create(c, own);
        return own;
    }

    private static boolean create(Context c, File root) {
        for (String name : FOLDERS) {
            File dir = new File(root, name);
            if (!dir.isDirectory() && !dir.mkdirs()) {
                return false;
            }
        }
        try {
            // keeps sprites and fight music out of the gallery and the players
            new File(root, ".nomedia").createNewFile();
            File help = new File(root, "LEIA-ME.txt");
            if (!help.exists()) {
                try (Writer w = new OutputStreamWriter(
                        new FileOutputStream(help), StandardCharsets.UTF_8)) {
                    w.write(c.getString(R.string.folder_help));
                }
            }
        } catch (IOException e) {
            return false;
        }
        return true;
    }

    /**
     * Move what was imported before the shared folder existed into it. What is
     * already there wins; a file is deleted only after its copy is whole.
     */
    static void adopt(Context c) throws IOException {
        File from = own(c);
        File to = shared();
        for (String name : FOLDERS) {
            move(new File(from, name), new File(to, name));
        }
        for (String name : new String[] {"rugen.toml", "profile.json", "online_history.json"}) {
            move(new File(from, name), new File(to, name));
        }
    }

    private static void move(File from, File to) throws IOException {
        if (from.isDirectory()) {
            if (!to.isDirectory() && !to.mkdirs()) {
                throw new IOException(to.getPath());
            }
            File[] files = from.listFiles();
            if (files != null) {
                for (File f : files) {
                    move(f, new File(to, f.getName()));
                }
            }
            from.delete(); // only when nothing stayed behind
        } else if (from.isFile() && !to.exists()) {
            File part = new File(to.getParentFile(), "." + to.getName() + ".part");
            try (InputStream in = new FileInputStream(from);
                    OutputStream out = new FileOutputStream(part)) {
                copy(in, out);
            }
            if (part.length() != from.length() || !part.renameTo(to)) {
                part.delete();
                throw new IOException(to.getPath());
            }
            from.delete();
        }
    }

    static void copy(InputStream in, OutputStream out) throws IOException {
        byte[] buf = new byte[1 << 16];
        for (int n; (n = in.read(buf)) > 0; ) {
            out.write(buf, 0, n);
        }
    }
}
