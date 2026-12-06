import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.Looper;
import dalvik.system.PathClassLoader;

import java.io.File;
import java.io.FileOutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.Arrays;

public final class SettingsArtwork {
    private static final String PACKAGE = "com.jrees.wowcompanion.";
    private static final int HEIGHT = 108;
    private static final int WIDTH = 216;
    private static final int WIDE = 460;
    private static final int SCALE = 2;

    private final PathClassLoader app;
    private final File output;
    private final Class<?> callbackType;
    private final Object noCallback;

    private SettingsArtwork(String apk, File output) throws Exception {
        app = new PathClassLoader(apk, SettingsArtwork.class.getClassLoader());
        this.output = output;
        callbackType = app.loadClass("kotlin.jvm.functions.Function0");
        Object unit = app.loadClass("kotlin.Unit").getField("INSTANCE").get(null);
        noCallback = Proxy.newProxyInstance(app, new Class<?>[]{ callbackType },
                (proxy, method, arguments) -> unit);
    }

    public static void main(String[] args) {
        try {
            if (Looper.getMainLooper() == null) Looper.prepareMainLooper();
            if (Typeface.DEFAULT == null) {
                Typeface.class.getMethod("loadPreinstalledSystemFontMap").invoke(null);
            }
            new SettingsArtwork(args[0], new File(args[1])).export();
            System.exit(0);
        } catch (Throwable error) {
            error.printStackTrace(System.err);
            System.exit(1);
        }
    }

    private void export() throws Exception {
        // ArtHarvest is intentionally uninitialized. With an empty legacy art directory,
        // all previews use DS Forever's drawings without importing game textures.
        Class<?> voice = type("Voice$Mode");
        Class<?> generalLook = type("GeneralPictures$Look");
        Object look = generalLook.getConstructor(boolean.class, voice)
                .newInstance(false, voice.getField("DEVICE").get(null));
        picture("GeneralPictures", "theme", WIDE, generalLook, look, "theme");
        picture("GeneralPictures", "swap", WIDTH, generalLook, look, "display");

        Class<?> env = type("BottomTiles$Env");
        Class<?> bottomLook = type("BottomPictures$Look");
        Object bottom = bottomLook.getConstructor(env, boolean.class)
                .newInstance(env.getConstructor(type("PadMapModel$Dpad"), String.class)
                        .newInstance(null, null), false);
        Method bottomDraw = method("BottomPictures", String.class, bottomLook, Long.class, int.class);
        Context context = new ContextWrapper(null);
        for (String[] tile : new String[][] {
                {"layout", "home"}, {"rest", "rest"}, {"swing", "swing"},
                {"clock", "clock"}, {"xpbar", "xp"}, {"homereset", "reset-home"},
                {"zoom", "minimap"},
        }) {
            render(tile[1], WIDTH, bottomDraw, context, tile[0], bottom, null, 0);
        }

        Class<?> tileLook = type("TilePictures$Look");
        Object top = defaults(tileLook);
        for (String[] tile : new String[][] {
                {"hudmode", "hud"}, {"uftarget", "target"}, {"ufparty", "party"},
                {"compass", "navigation"}, {"dialogs", "windows"},
        }) {
            picture("TilePictures", tile[0], WIDTH, tileLook, top, tile[1]);
        }

        Class<?> controllerLook = type("ControllerPictures$Look");
        Object controller = defaults(controllerLook);
        for (String[] tile : new String[][] {
                {"abxy", "buttons"}, {"glyphs", "glyphs"}, {"smarty", "smart-y"},
                {"holdtime", "hold"}, {"pause", "pause-wheel"}, {"item", "item-wheel"},
                {"spell", "spell-wheel"}, {"classL", "left-wheel"}, {"classR", "right-wheel"},
                {"petb", "pet"}, {"startattack", "combat"},
        }) {
            int width = tile[0].equals("smarty") ? WIDE : WIDTH;
            picture("ControllerPictures", tile[0], width, controllerLook, controller, tile[1]);
        }

        Class<?> addons = type("ThirdPartyAddons");
        Method addonDraw = method("AddonPictures", type("ThirdPartyAddons$Addon"),
                boolean.class, callbackType);
        for (String[] tile : new String[][] {
                {"POLESTAR", "polestar"}, {"SPOKEN", "spoken"}, {"MANNERS", "manners"},
                {"SPARKLES", "sparkles"}, {"SMART_GRAPHICS", "addon-graphics"}, {"QUESTTRAIL", "quest-trail"},
        }) {
            Object addon = addons.getMethod("get" + tile[0]).invoke(instance(addons));
            render(tile[1], WIDTH, addonDraw, null, addon, false, noCallback);
        }

        Class<?> performanceState = type("PerformanceTileModel$State");
        Object performance = defaults(performanceState);
        Method performanceDraw = method("PerformancePictures", String.class, performanceState,
                float.class, boolean.class, callbackType);
        for (String[] tile : new String[][] {
                {"frame_limit", "frames"}, {"memory", "memory"}, {"smart_graphics", "graphics"},
        }) {
            render(tile[1], WIDTH, performanceDraw, null, tile[0], performance, 0f, false, noCallback);
        }
    }

    private Class<?> type(String name) throws ClassNotFoundException {
        return app.loadClass(PACKAGE + name);
    }

    private static Object instance(Class<?> type) throws Exception {
        var field = type.getDeclaredField("INSTANCE");
        field.setAccessible(true);
        return field.get(null);
    }

    private static Object defaults(Class<?> type) throws Exception {
        // These Kotlin data classes use an integer mask before DefaultConstructorMarker.
        for (Constructor<?> ctor : type.getConstructors()) {
            Class<?>[] types = ctor.getParameterTypes();
            if (types.length == 0
                    || !types[types.length - 1].getName().equals("kotlin.jvm.internal.DefaultConstructorMarker")) {
                continue;
            }
            Object[] args = new Object[types.length];
            for (int index = 0; index < types.length - 2; index++) {
                Class<?> param = types[index];
                if (param == boolean.class) args[index] = false;
                if (param == int.class) args[index] = 0;
                if (param == float.class) args[index] = 0f;
            }
            args[types.length - 2] = -1;
            return ctor.newInstance(args);
        }
        throw new NoSuchMethodException("Kotlin defaults for " + type.getName());
    }

    private Method method(String renderer, Class<?> id, Class<?>... arguments) throws Exception {
        Class<?>[] signature = new Class<?>[arguments.length + 4];
        signature[0] = Canvas.class;
        signature[1] = Context.class;
        signature[2] = id;
        signature[3] = RectF.class;
        System.arraycopy(arguments, 0, signature, 4, arguments.length);
        return type(renderer).getMethod("draw", signature);
    }

    private void picture(String renderer, String id, int width, Class<?> stateType, Object state,
            String file) throws Exception {
        render(file, width, method(renderer, String.class, stateType), null, id, state);
    }

    private void render(String name, int width, Method draw, Context context, Object id,
            Object... arguments) throws Exception {
        Bitmap bitmap = Bitmap.createBitmap(width * SCALE, HEIGHT * SCALE, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bitmap);
        canvas.scale(SCALE, SCALE);
        Object[] args = Arrays.copyOf(new Object[] { canvas, context, id, new RectF(0, 0, width, HEIGHT) },
                arguments.length + 4);
        System.arraycopy(arguments, 0, args, 4, arguments.length);
        Object rendered = draw.invoke(instance(draw.getDeclaringClass()), args);
        if (Boolean.FALSE.equals(rendered)) throw new IllegalArgumentException("Unknown tile " + id);
        try (var file = new FileOutputStream(new File(output, name + ".png"))) {
            if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, file)) {
                throw new IllegalStateException("Could not save " + name);
            }
        }
        bitmap.recycle();
        System.out.println(name);
    }
}
