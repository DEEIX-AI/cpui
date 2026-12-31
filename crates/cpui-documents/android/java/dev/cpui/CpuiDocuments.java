package dev.cpui;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;

import java.io.IOException;
import java.util.LinkedHashSet;
import java.util.Locale;
import java.util.Set;

/** Storage Access Framework bridge for cpui-documents. */
public final class CpuiDocuments {
    private static final int MULTIPLE = 1;
    private static final int SAVE = 2;
    private static final int FOLDER = 3;

    // Null means unavailable, an empty array means the user cancelled.
    private static native void picked(String[] uris, boolean folder, boolean read, boolean write);

    private static void unavailable() {
        picked(null, false, false, false);
    }

    public static void show(CpuiActivity activity, int kind, String name, String[] extensions) {
        Intent intent = new Intent(kind == FOLDER ? Intent.ACTION_OPEN_DOCUMENT_TREE
                : kind == SAVE ? Intent.ACTION_CREATE_DOCUMENT : Intent.ACTION_OPEN_DOCUMENT);
        if (kind != FOLDER) {
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            setTypes(intent, extensions);
            if (kind == MULTIPLE) {
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            } else if (kind == SAVE && !name.isEmpty()) {
                intent.putExtra(Intent.EXTRA_TITLE, name);
            }
        }
        activity.runOnUiThread(() -> {
            if (activity.isDestroyed() || activity.isFinishing() || activity.documents != null) {
                unavailable();
                return;
            }
            activity.documents = (result, data) -> {
                if (result == Activity.RESULT_CANCELED) {
                    picked(new String[0], false, false, false);
                } else if (result == Activity.RESULT_OK && data != null) {
                    int flags = data.getFlags();
                    boolean read = (flags & Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0;
                    boolean write = (flags & Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0;
                    picked((kind == SAVE ? write : read) ? choices(data, kind) : null,
                            kind == FOLDER, read, write);
                } else {
                    unavailable();
                }
            };
            try {
                activity.startActivityForResult(intent, CpuiActivity.DOCUMENTS);
            } catch (ActivityNotFoundException | SecurityException denied) {
                activity.documents = null;
                unavailable();
            }
        });
    }

    private static void setTypes(Intent intent, String[] extensions) {
        Set<String> types = new LinkedHashSet<>();
        MimeTypeMap map = MimeTypeMap.getSingleton();
        for (String extension : extensions) {
            String type = map.getMimeTypeFromExtension(extension.toLowerCase(Locale.ROOT));
            // Never filter out a requested extension just because Android does not know it.
            if (type == null) {
                intent.setType("*/*");
                return;
            }
            types.add(type);
        }
        intent.setType(types.size() == 1 ? types.iterator().next() : "*/*");
        if (types.size() > 1) {
            intent.putExtra(Intent.EXTRA_MIME_TYPES, types.toArray(new String[0]));
        }
    }

    private static String[] choices(Intent data, int kind) {
        ClipData clip = kind == MULTIPLE ? data.getClipData() : null;
        int count = clip == null ? 1 : clip.getItemCount();
        if (count == 0) {
            return null;
        }
        String[] result = new String[count];
        for (int i = 0; i < count; i++) {
            Uri uri = clip == null ? data.getData() : clip.getItemAt(i).getUri();
            if (uri == null || !"content".equals(uri.getScheme())
                    || uri.getAuthority() == null || uri.getAuthority().isEmpty()) {
                return null;
            }
            // A file can be a child document under a tree. Only a bare tree names the root.
            boolean tree = DocumentsContract.isTreeUri(uri) && uri.getPathSegments().size() == 2;
            if ((kind == FOLDER) != tree) {
                return null;
            }
            result[i] = uri.toString();
        }
        return result;
    }

    public static ParcelFileDescriptor open(Context context, String uri, boolean write)
            throws IOException {
        return context.getContentResolver().openFileDescriptor(Uri.parse(uri), write ? "wt" : "r");
    }

    public static void finish(ParcelFileDescriptor file, boolean success) throws IOException {
        try (file) {
            if (success) {
                file.checkError();
            } else {
                file.closeWithError("Document transfer failed");
            }
        }
    }

    private static Uri root(String tree) {
        Uri uri = Uri.parse(tree);
        String id = DocumentsContract.getTreeDocumentId(uri);
        return DocumentsContract.buildDocumentUriUsingTree(uri, id);
    }

    public static String displayName(Context context, String uri, boolean folder) {
        String[] columns = {OpenableColumns.DISPLAY_NAME};
        try (Cursor cursor = context.getContentResolver().query(
                folder ? root(uri) : Uri.parse(uri), columns, null, null, null)) {
            return cursor != null && cursor.moveToFirst() ? cursor.getString(0) : null;
        }
    }

    public static String create(Context context, String tree, String name, String mime)
            throws IOException {
        Uri parent = root(tree);
        Uri child = DocumentsContract.createDocument(
                context.getContentResolver(), parent, mime, name);
        if (child == null || !parent.getAuthority().equals(child.getAuthority())) {
            return null;
        }
        // Preserve the selected tree's grant, even if the provider returned a plain document URI.
        return DocumentsContract.buildDocumentUriUsingTree(
                parent, DocumentsContract.getDocumentId(child)).toString();
    }
}
