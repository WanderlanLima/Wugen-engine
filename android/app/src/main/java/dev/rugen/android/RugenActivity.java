package dev.rugen.android;

import android.Manifest;
import android.app.ActivityManager;
import android.app.AlertDialog;
import android.app.ApplicationExitInfo;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.graphics.Matrix;
import android.hardware.input.InputManager;
import android.media.ExifInterface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.view.InputDevice;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.EditText;
import android.widget.PopupWindow;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The game's window. Rendering and the lifecycle belong to NativeActivity and
 * winit; this class hands over the input they do not cover (gamepad hats and
 * triggers, text) and what only Java can ask the system for. The other side is
 * crates/app/src/android.rs, which calls the public methods below by name from
 * the game's thread.
 */
public final class RugenActivity extends NativeActivity implements InputManager.InputDeviceListener {
    static {
        // NativeActivity loads the library for itself only: this resolves the
        // native methods of this class
        System.loadLibrary("rugen");
    }

    private static final int PICK_FIGHTERS = 1;
    private static final int PICK_STAGES = 2;
    private static final int SEND_FILES = 11;
    private static final int SEND_FOLDER = 12;
    private static final int SEND_PICTURE = 13;
    private static final int SEND_VIDEO = 14;
    /** The longest side of a picture handed to the game. */
    private static final int PICTURE = 1440;
    private static final int NOTIFY = 40;
    /** YouTube's player over the title, while it is on. */
    private PopupWindow film;
    /** The notification was asked for once. */
    private boolean asked;

    private static native void nativeTouch(int id, int phase, float x, float y);

    private static native void nativeKey(int code, int unicode, boolean pressed);

    private static native void nativePadKey(int id, String name, int code, boolean pressed);

    /** Left stick x / y, hat x / y, left and right trigger. */
    private static native void nativePadAxes(int id, String name, float[] axes);

    private static native void nativePadGone(int id);

    private static native void nativeText(String text);

    private static native void nativeImported();

    /** 1: the video of {@link #playVideo} plays; 2: it is over. */
    private static native void nativeFilm(int how);

    private static native void nativePicked(String paths);

    private static native void nativeLink(String url);

    private static native void nativeDestroyed();

    private static native void nativeUpdate(String version);

    private String launchLink;
    private final Updater updater = new Updater(this, RugenActivity::nativeUpdate);

    @Override
    protected void onCreate(Bundle state) {
        // before super.onCreate: that starts the game's thread, which asks for it
        launchLink = linkOf(getIntent());
        super.onCreate(state);
        // NativeActivity asked for the raw input queue; without it, events
        // take the ordinary way through the dispatch* methods below
        getWindow().takeInputQueue(null);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        InputManager im = (InputManager) getSystemService(INPUT_SERVICE);
        im.registerInputDeviceListener(this, null);
        hideBars();
    }

    @Override
    protected void onDestroy() {
        ((InputManager) getSystemService(INPUT_SERVICE)).unregisterInputDeviceListener(this);
        closeVideo();
        InviteService.hold(this, false);
        InviteService.send(this, null);
        // super.onDestroy waits for the game's thread to end: tell it first
        nativeDestroyed();
        super.onDestroy();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        String link = linkOf(intent);
        if (link != null) {
            nativeLink(link);
        }
    }

    private static String linkOf(Intent intent) {
        Uri data = intent == null ? null : intent.getData();
        return data != null && "rugen".equalsIgnoreCase(data.getScheme()) ? data.toString() : null;
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) {
            hideBars();
        }
    }

    @SuppressWarnings("deprecation") // the replacement needs API 30
    private void hideBars() {
        getWindow().getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    // ------------------------------------------------------------------ input

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        int i = e.getActionIndex();
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                nativeTouch(e.getPointerId(i), 0, e.getX(i), e.getY(i));
                break;
            case MotionEvent.ACTION_MOVE:
                for (int p = 0; p < e.getPointerCount(); p++) {
                    nativeTouch(e.getPointerId(p), 1, e.getX(p), e.getY(p));
                }
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                nativeTouch(e.getPointerId(i), 2, e.getX(i), e.getY(i));
                break;
            case MotionEvent.ACTION_CANCEL:
                for (int p = 0; p < e.getPointerCount(); p++) {
                    nativeTouch(e.getPointerId(p), 3, e.getX(p), e.getY(p));
                }
                break;
            default:
                return false;
        }
        return true;
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        if (e.isSystem() && code != KeyEvent.KEYCODE_BACK) {
            return super.dispatchKeyEvent(e); // volume, media, power...
        }
        if (e.getRepeatCount() > 0) {
            return true;
        }
        boolean pressed = e.getAction() == KeyEvent.ACTION_DOWN;
        if (KeyEvent.isGamepadButton(code)
                || (isPad(e.getDevice()) && code >= KeyEvent.KEYCODE_DPAD_UP
                        && code <= KeyEvent.KEYCODE_DPAD_CENTER)) {
            nativePadKey(e.getDeviceId(), nameOf(e.getDevice()), code, pressed);
        } else {
            nativeKey(code, e.getUnicodeChar(), pressed);
        }
        return true;
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        if (!e.isFromSource(InputDevice.SOURCE_JOYSTICK)
                || e.getActionMasked() != MotionEvent.ACTION_MOVE) {
            return super.dispatchGenericMotionEvent(e);
        }
        nativePadAxes(e.getDeviceId(), nameOf(e.getDevice()), new float[] {
            e.getAxisValue(MotionEvent.AXIS_X),
            e.getAxisValue(MotionEvent.AXIS_Y),
            e.getAxisValue(MotionEvent.AXIS_HAT_X),
            e.getAxisValue(MotionEvent.AXIS_HAT_Y),
            // a pad reports its triggers under one name or the other
            Math.max(e.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                    e.getAxisValue(MotionEvent.AXIS_BRAKE)),
            Math.max(e.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                    e.getAxisValue(MotionEvent.AXIS_GAS)),
        });
        return true;
    }

    private static boolean isPad(InputDevice d) {
        return d != null && (d.supportsSource(InputDevice.SOURCE_GAMEPAD)
                || d.supportsSource(InputDevice.SOURCE_JOYSTICK));
    }

    private static String nameOf(InputDevice d) {
        return d == null ? "Gamepad" : d.getName();
    }

    @Override
    public void onInputDeviceAdded(int id) {}

    @Override
    public void onInputDeviceChanged(int id) {}

    @Override
    public void onInputDeviceRemoved(int id) {
        nativePadGone(id);
    }

    // --------------------------------------------- called from the game's thread

    public synchronized String takeLaunchLink() {
        String link = launchLink;
        launchLink = null;
        return link;
    }

    public String systemLanguage() {
        Locale l = getResources().getConfiguration().getLocales().get(0);
        return l.getLanguage() + (l.getCountry().isEmpty() ? "" : "-" + l.getCountry());
    }

    public void toast(String text) {
        runOnUiThread(() -> Toast.makeText(this, text, Toast.LENGTH_LONG).show());
    }

    public boolean openUrl(String url) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        }
    }

    public boolean copyText(String text) {
        ClipboardManager c = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        c.setPrimaryClip(ClipData.newPlainText("rugen", text));
        return true;
    }

    /** The system's share sheet with `text`: which messenger is the player's choice. */
    public boolean shareText(String text) {
        try {
            startActivity(Intent.createChooser(new Intent(Intent.ACTION_SEND)
                    .setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, text), null));
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        }
    }

    /** Keep the game running while another app is in front, or no longer. */
    public void hold(boolean on) {
        InviteService.hold(this, on);
    }

    /** The owner's files are on their way (what to say of it); null: no longer. */
    public void sending(String what) {
        if (what != null && !asked && Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED) {
            // it goes without it too, only out of sight
            asked = true;
            runOnUiThread(() -> requestPermissions(
                    new String[] {Manifest.permission.POST_NOTIFICATIONS}, NOTIFY));
        }
        InviteService.send(this, what);
    }

    /** How the game ended the last times: "ms|reason|description", one per line. */
    public String endings() {
        if (Build.VERSION.SDK_INT < 30) {
            return "";
        }
        StringBuilder out = new StringBuilder();
        for (ApplicationExitInfo e : getSystemService(ActivityManager.class)
                .getHistoricalProcessExitReasons(null, 0, 10)) {
            // (the first-run screen is a process of its own)
            if (!getPackageName().equals(e.getProcessName())) {
                continue;
            }
            String more = e.getDescription() == null ? "" : e.getDescription();
            out.append(e.getTimestamp()).append('|').append(e.getReason()).append('|')
                    .append(more.replace('\n', ' ')).append('\n');
        }
        return out.toString();
    }

    public String pasteText() {
        ClipboardManager c = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        ClipData d = c.getPrimaryClip();
        if (d == null || d.getItemCount() == 0) {
            return null;
        }
        CharSequence t = d.getItemAt(0).coerceToText(this);
        return t == null ? null : t.toString();
    }

    /**
     * Show why the game stopped. Its process is about to end, and its main
     * thread may be waiting for it: SetupActivity has a process of its own.
     */
    public void showFatal(String text) {
        startActivity(new Intent(this, SetupActivity.class)
                .putExtra(SetupActivity.ERROR, text)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
    }

    /** The folder with chars/, stages/ and the rest. */
    public String contentRoot() {
        return Storage.root(this).getPath();
    }

    public String versionName() throws android.content.pm.PackageManager.NameNotFoundException {
        return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
    }

    public void checkUpdate(boolean manual) {
        updater.check(manual);
    }

    public void showUpdate() {
        updater.show();
    }

    /** Edit a text box of the game's menus; the answer goes to nativeText. */
    public void editText(String text, boolean secret) {
        runOnUiThread(() -> {
            EditText box = new EditText(this);
            box.setInputType(InputType.TYPE_CLASS_TEXT | (secret
                    ? InputType.TYPE_TEXT_VARIATION_PASSWORD
                    : InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD));
            box.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
            box.setSingleLine(true);
            if (secret) {
                // setSingleLine replaced the dots
                box.setTransformationMethod(
                        android.text.method.PasswordTransformationMethod.getInstance());
            }
            box.setText(text);
            box.setSelection(box.length());
            boolean[] sent = new boolean[1];
            AlertDialog dialog = new AlertDialog.Builder(this)
                    .setView(box)
                    .setPositiveButton(android.R.string.ok, (d, which) -> {
                        sent[0] = true;
                        nativeText(box.getText().toString());
                    })
                    .setNegativeButton(android.R.string.cancel, null)
                    .setOnDismissListener(d -> {
                        if (!sent[0]) {
                            nativeText(null);
                        }
                    })
                    .create();
            box.setOnEditorActionListener((v, action, key) -> {
                dialog.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
                return true;
            });
            dialog.getWindow().setSoftInputMode(
                    WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            dialog.show();
            box.requestFocus();
        });
    }

    // ----------------------------------------------------------------- import

    public void showImport() {
        runOnUiThread(() -> new AlertDialog.Builder(this)
                .setTitle(R.string.import_title)
                .setItems(new CharSequence[] {
                    getString(R.string.import_fighters), getString(R.string.import_stages),
                    getString(R.string.folder_title),
                }, (d, which) -> {
                    if (which == 2) {
                        showFolder();
                    } else {
                        pick(which == 0 ? PICK_FIGHTERS : PICK_STAGES);
                    }
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show());
    }

    /** Say where the folder is, or ask for it again (the game restarts). */
    private void showFolder() {
        if (Storage.allowed(this)) {
            new AlertDialog.Builder(this)
                    .setTitle(Storage.shared().getPath())
                    .setMessage(R.string.folder_help)
                    .setPositiveButton(android.R.string.ok, null)
                    .show();
            return;
        }
        startActivity(new Intent(this, SetupActivity.class)
                .putExtra(SetupActivity.ASK, true)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
    }

    private void pick(int request) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*") // .rgc and .rgs have no MIME type
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        try {
            startActivityForResult(i, request);
        } catch (ActivityNotFoundException e) {
            toast(getString(R.string.no_picker));
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == Updater.ALLOW_INSTALL) {
            updater.installAllowed();
            return;
        }
        if (request == SEND_FILES || request == SEND_FOLDER || request == SEND_VIDEO) {
            List<Uri> chosen = result == RESULT_OK && data != null ? uris(data) : new ArrayList<>();
            boolean folder = request == SEND_FOLDER;
            new Thread(() -> nativePicked(toSend(chosen, folder)), "send").start();
            return;
        }
        if (request == SEND_PICTURE) {
            List<Uri> chosen = result == RESULT_OK && data != null ? uris(data) : new ArrayList<>();
            new Thread(() -> nativePicked(chosen.isEmpty() ? "" : picture(chosen.get(0))), "picture")
                    .start();
            return;
        }
        if (result != RESULT_OK || data == null
                || (request != PICK_FIGHTERS && request != PICK_STAGES)) {
            return;
        }
        List<Uri> picked = uris(data);
        new Thread(() -> copyAll(picked, request == PICK_STAGES), "import").start();
    }

    private static List<Uri> uris(Intent data) {
        List<Uri> picked = new ArrayList<>();
        ClipData many = data.getClipData();
        if (many != null) {
            for (int i = 0; i < many.getItemCount(); i++) {
                picked.add(many.getItemAt(i).getUri());
            }
        } else if (data.getData() != null) {
            picked.add(data.getData());
        }
        return picked;
    }

    // ------------------------------------------------- the owner's page: send

    /** Open the phone's file manager on files, or on a folder. */
    public void pickToSend(boolean folder) {
        runOnUiThread(() -> {
            Intent i = folder
                    ? new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                    : new Intent(Intent.ACTION_GET_CONTENT)
                            .addCategory(Intent.CATEGORY_OPENABLE)
                            .setType("*/*")
                            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            try {
                startActivityForResult(i, folder ? SEND_FOLDER : SEND_FILES);
            } catch (ActivityNotFoundException e) {
                // no app hands files over: the game shows them itself, once
                // it may read them
                String roots = storageRoots();
                if (roots.isEmpty()) {
                    toast(getString(R.string.no_picker_allow));
                    showFolder();
                }
                nativePicked(roots);
            }
        });
    }

    /** Open the phone's pictures: one for a fighter's card. */
    public void pickPicture() {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_GET_CONTENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("image/*");
            try {
                startActivityForResult(i, SEND_PICTURE);
            } catch (ActivityNotFoundException e) {
                toast(getString(R.string.no_picker));
                nativePicked("");
            }
        });
    }

    /** Open the phone's videos: one for the title. */
    public void pickVideo() {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_GET_CONTENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("video/*");
            try {
                startActivityForResult(i, SEND_VIDEO);
            } catch (ActivityNotFoundException e) {
                toast(getString(R.string.no_picker));
                nativePicked("");
            }
        });
    }

    // -------------------------------------------------- a video of YouTube's

    /**
     * YouTube's own player, silent, over "x y w h" of the window. The game
     * draws on the window itself, so the player gets one of its own.
     */
    public void playVideo(String id, String at) {
        String[] n = at.split(" ");
        runOnUiThread(() -> {
            closeVideo();
            if (isFinishing() || !id.matches("[A-Za-z0-9_-]{11}")) {
                return;
            }
            try {
                WebView web = new WebView(this);
                WebSettings s = web.getSettings();
                s.setJavaScriptEnabled(true);
                s.setMediaPlaybackRequiresUserGesture(false);
                s.setAllowFileAccess(false);
                s.setAllowContentAccess(false);
                web.setBackgroundColor(0xff000000);
                web.setWebViewClient(new WebViewClient() {
                    @Override
                    public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                        // (the player's own frame stays; what is tapped in it
                        // opens outside)
                        if (r.isForMainFrame() && r.hasGesture()) {
                            openUrl(r.getUrl().toString());
                        }
                        return r.isForMainFrame();
                    }

                    @Override
                    public void onReceivedError(WebView v, WebResourceRequest r,
                            WebResourceError e) {
                        if (r.getUrl().getPath() != null
                                && r.getUrl().getPath().startsWith("/embed/")) {
                            failed(v);
                        }
                    }
                });
                // the page tells how the video does by its title: "on 1",
                // "over 2", "no 3" (nothing of the game is within its reach)
                web.setWebChromeClient(new WebChromeClient() {
                    @Override
                    public void onReceivedTitle(WebView v, String title) {
                        if (v != playing() || title == null) {
                            return;
                        }
                        if (title.startsWith("on ")) {
                            nativeFilm(1);
                        } else if (title.startsWith("over ")) {
                            nativeFilm(2);
                        } else if (title.startsWith("no ")) {
                            failed(v);
                        }
                    }
                });
                // (YouTube asks who shows it: the page is this app's)
                web.loadDataWithBaseURL("https://" + getPackageName(),
                        "<!doctype html><meta name=viewport content='width=device-width'>"
                                + "<meta name=referrer content='strict-origin-when-cross-origin'>"
                                + "<style>*{margin:0;border:0;background:#000}"
                                + "iframe{position:fixed;width:100%;height:100%}</style>"
                                + "<iframe id=f allow='autoplay; encrypted-media' src='"
                                + "https://www.youtube.com/embed/" + id
                                + "?autoplay=1&mute=1&playsinline=1&rel=0&enablejsapi=1&origin="
                                + "https://" + getPackageName() + "'></iframe>"
                                + "<script>var n=0,p;function say(w){document.title=w+' '+(++n)}"
                                + "function onYouTubeIframeAPIReady(){p=new YT.Player('f',{events:{"
                                + "onStateChange:function(e){if(e.data==1)say('on');"
                                + "if(e.data==0){say('over');p.seekTo(0);p.playVideo()}},"
                                + "onError:function(){say('no')}}})}</script>"
                                + "<script src='https://www.youtube.com/iframe_api'></script>",
                        "text/html", "utf-8", null);
                PopupWindow p = new PopupWindow(web,
                        Integer.parseInt(n[2]), Integer.parseInt(n[3]), false);
                p.setClippingEnabled(false);
                if (Build.VERSION.SDK_INT >= 29) {
                    p.setIsLaidOutInScreen(true);
                }
                p.showAtLocation(getWindow().getDecorView(), Gravity.TOP | Gravity.LEFT,
                        Integer.parseInt(n[0]), Integer.parseInt(n[1]));
                film = p;
            } catch (RuntimeException e) {
                // a phone with no WebView, or a window on its way out
                android.util.Log.w("wugen", "youtube", e);
                film = null;
            }
        });
    }

    /** It does not play here: the banner under it is enough. */
    private void failed(WebView v) {
        v.post(() -> {
            if (v == playing()) {
                closeVideo();
                nativeFilm(2);
            }
        });
    }

    public void stopVideo() {
        runOnUiThread(this::closeVideo);
    }

    private void closeVideo() {
        PopupWindow p = film;
        film = null;
        if (p == null) {
            return;
        }
        WebView web = (WebView) p.getContentView();
        try {
            p.dismiss();
        } catch (IllegalArgumentException e) {
            // its window went first
        }
        web.destroy();
    }

    private WebView playing() {
        return film == null ? null : (WebView) film.getContentView();
    }

    @Override
    protected void onPause() {
        if (playing() != null) {
            playing().onPause();
        }
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (playing() != null) {
            playing().onResume();
        }
    }

    /** The picture as a PNG the game reads, whatever it was; empty: it is none. */
    private String picture(Uri uri) {
        File to = new File(new File(new File(getCacheDir(), "wugen-send"),
                Long.toString(System.currentTimeMillis())), "0/imagem.png");
        try {
            Bitmap b = upright(uri);
            if (b == null) {
                throw new IOException(getString(R.string.unreadable));
            }
            float k = Math.min(1f, (float) PICTURE / Math.max(b.getWidth(), b.getHeight()));
            if (k < 1f) {
                b = Bitmap.createScaledBitmap(b, Math.max(1, Math.round(b.getWidth() * k)),
                        Math.max(1, Math.round(b.getHeight() * k)), true);
            }
            File dir = to.getParentFile();
            if (!dir.isDirectory() && !dir.mkdirs()) {
                throw new IOException(dir.getPath());
            }
            try (OutputStream out = new FileOutputStream(to)) {
                b.compress(Bitmap.CompressFormat.PNG, 100, out);
            }
            return to.getPath();
        } catch (IOException | RuntimeException | OutOfMemoryError e) {
            toast(getString(R.string.unreadable) + '\n' + e.getMessage());
            return "";
        }
    }

    /** Read the picture no bigger than it has to be, turned as it was taken. */
    private Bitmap upright(Uri uri) throws IOException {
        if (Build.VERSION.SDK_INT >= 28) {
            return ImageDecoder.decodeBitmap(
                    ImageDecoder.createSource(getContentResolver(), uri), (d, info, source) -> {
                        // (its pixels are read back)
                        d.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                        int n = shrink(info.getSize().getWidth(), info.getSize().getHeight());
                        d.setTargetSampleSize(n);
                    });
        }
        BitmapFactory.Options o = new BitmapFactory.Options();
        o.inJustDecodeBounds = true;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            BitmapFactory.decodeStream(in, null, o);
        }
        o.inSampleSize = shrink(o.outWidth, o.outHeight);
        o.inJustDecodeBounds = false;
        Bitmap b;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            b = BitmapFactory.decodeStream(in, null, o);
        }
        int turn = 0;
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            int how = in == null ? 0 : new ExifInterface(in).getAttributeInt(
                    ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL);
            turn = how == ExifInterface.ORIENTATION_ROTATE_90 ? 90
                    : how == ExifInterface.ORIENTATION_ROTATE_180 ? 180
                    : how == ExifInterface.ORIENTATION_ROTATE_270 ? 270 : 0;
        }
        if (b == null || turn == 0) {
            return b;
        }
        Matrix m = new Matrix();
        m.postRotate(turn);
        return Bitmap.createBitmap(b, 0, 0, b.getWidth(), b.getHeight(), m, true);
    }

    private static int shrink(int w, int h) {
        int n = 1;
        while (Math.max(w, h) / (n * 2) >= PICTURE) {
            n *= 2;
        }
        return n;
    }

    /** The phone's storage and its cards, one per line; empty: not allowed. */
    public String storageRoots() {
        if (!Storage.allowed(this)) {
            return "";
        }
        StringBuilder roots = new StringBuilder();
        roots.append(Environment.getExternalStorageDirectory().getPath()).append('\n');
        for (File own : getExternalFilesDirs(null)) {
            // /storage/1A2B-3C4D/Android/data/<package>/files
            int at = own == null ? -1 : own.getPath().indexOf("/Android/data/");
            if (at < 0) {
                continue;
            }
            File card = new File(own.getPath().substring(0, at));
            if (!card.equals(Environment.getExternalStorageDirectory()) && card.canRead()) {
                roots.append(card.getPath()).append('\n');
            }
        }
        return roots.toString();
    }

    /** The chosen files as paths, one per line: their own, else of a copy. */
    private String toSend(List<Uri> chosen, boolean folder) {
        File home = new File(new File(getCacheDir(), "wugen-send"),
                Long.toString(System.currentTimeMillis()));
        StringBuilder paths = new StringBuilder();
        StringBuilder failed = new StringBuilder();
        int n = 0;
        for (Uri uri : chosen) {
            String name = "";
            try {
                String id = folder
                        ? DocumentsContract.getTreeDocumentId(uri)
                        : DocumentsContract.isDocumentUri(this, uri)
                                ? DocumentsContract.getDocumentId(uri) : "";
                File file = realFile(uri.getAuthority(), id);
                if (file == null) {
                    File dir = new File(home, Integer.toString(n++));
                    name = folder
                            ? fileName(DocumentsContract.buildDocumentUriUsingTree(uri, id))
                            : fileName(uri);
                    file = new File(dir, name.isEmpty() ? "arquivo" : name);
                    if (folder) {
                        copyTree(uri, id, file, 0);
                    } else {
                        copyTo(uri, file);
                    }
                }
                paths.append(file.getPath()).append('\n');
            } catch (IOException | RuntimeException e) {
                failed.append('\n').append(name).append(": ").append(e.getMessage());
            }
        }
        if (failed.length() > 0) {
            toast(getString(R.string.unreadable) + failed);
        }
        return paths.toString();
    }

    /** Where a document of the phone's own storage is, if the game may read it. */
    private File realFile(String authority, String id) {
        if (!Storage.allowed(this)) {
            return null;
        }
        File file = null;
        int colon = id.indexOf(':');
        if ("com.android.externalstorage.documents".equals(authority) && colon > 0) {
            String volume = id.substring(0, colon);
            File root = "primary".equals(volume)
                    ? Environment.getExternalStorageDirectory() : new File("/storage", volume);
            file = new File(root, id.substring(colon + 1));
        } else if ("com.android.providers.downloads.documents".equals(authority)
                && id.startsWith("raw:")) {
            file = new File(id.substring(4));
        }
        return file != null && file.canRead() ? file : null;
    }

    private void copyTo(Uri uri, File to) throws IOException {
        File dir = to.getParentFile();
        if (!dir.isDirectory() && !dir.mkdirs()) {
            throw new IOException(dir.getPath());
        }
        try (InputStream in = getContentResolver().openInputStream(uri);
                OutputStream out = new FileOutputStream(to)) {
            if (in == null) {
                throw new IOException(getString(R.string.unreadable));
            }
            Storage.copy(in, out);
        } catch (IOException | RuntimeException e) {
            to.delete();
            throw e;
        }
    }

    private void copyTree(Uri tree, String id, File to, int depth) throws IOException {
        if (depth > 12 || (!to.isDirectory() && !to.mkdirs())) {
            throw new IOException(to.getPath());
        }
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id);
        try (Cursor c = getContentResolver().query(children, new String[] {
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_MIME_TYPE}, null, null, null)) {
            while (c != null && c.moveToNext()) {
                String child = c.getString(0);
                Uri uri = DocumentsContract.buildDocumentUriUsingTree(tree, child);
                String name = fileName(uri);
                if (name.isEmpty()) {
                    continue;
                }
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(c.getString(1))) {
                    copyTree(tree, child, new File(to, name), depth + 1);
                } else {
                    copyTo(uri, new File(to, name));
                }
            }
        }
    }

    private void copyAll(List<Uri> picked, boolean stages) {
        int done = 0;
        StringBuilder failed = new StringBuilder();
        for (Uri uri : picked) {
            String name = fileName(uri);
            try {
                copy(uri, name, stages);
                done++;
            } catch (IOException | SecurityException e) {
                failed.append('\n').append(name).append(": ").append(e.getMessage());
            }
        }
        if (done > 0) {
            nativeImported();
        }
        toast(getString(R.string.imported, done) + failed);
    }

    private void copy(Uri uri, String name, boolean stages) throws IOException {
        String ext = name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
        switch (ext) {
            case "zip":
                break;
            case "rgc":
                stages = false;
                break;
            case "rgs":
                stages = true;
                break;
            default:
                throw new IOException(getString(R.string.bad_type));
        }
        File dir = new File(Storage.root(this), stages ? "stages" : "chars");
        // a hidden name until it is whole: the game must not read half a file
        File part = new File(dir, "." + name + ".part");
        try (InputStream in = getContentResolver().openInputStream(uri);
                OutputStream out = new FileOutputStream(part)) {
            if (in == null) {
                throw new IOException(getString(R.string.unreadable));
            }
            Storage.copy(in, out);
        } catch (IOException | RuntimeException e) {
            part.delete();
            throw e;
        }
        if (!part.renameTo(new File(dir, name))) {
            part.delete();
            throw new IOException(getString(R.string.unreadable));
        }
    }

    /** The document's own name, without anything a path could be made of. */
    private String fileName(Uri uri) {
        String name = null;
        try (Cursor c = getContentResolver().query(uri,
                new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                name = c.getString(0);
            }
        } catch (RuntimeException e) {
            // a provider may refuse the query and still open the file
        }
        if (name == null) {
            name = uri.getLastPathSegment();
        }
        name = name == null ? "" : name.replaceAll("[\\\\/:*?\"<>|\\x00-\\x1f]", "_");
        return name.replaceAll("^\\.+", "");
    }
}
