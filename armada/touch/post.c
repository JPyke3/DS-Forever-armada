#include <stdint.h>

#ifdef _WIN32
#define IMPORT __declspec(dllimport)
#else
#define IMPORT
#endif

typedef void *Handle;
typedef uint16_t Wide;
typedef uint32_t Dword;
typedef struct { Dword low, high; } FileTime;
typedef struct { int32_t left, top, right, bottom; } Rect;
typedef int (*EnumCallback)(Handle, intptr_t);

IMPORT Handle GetStdHandle(Dword);
IMPORT const Wide *GetCommandLineW(void);
IMPORT Handle CreateFileW(const Wide *, Dword, Dword, void *, Dword, Dword, Handle);
IMPORT int ReadFile(Handle, void *, Dword, Dword *, void *);
IMPORT int WriteFile(Handle, const void *, Dword, Dword *, void *);
IMPORT void ExitProcess(Dword);
IMPORT void GetSystemTimeAsFileTime(FileTime *);
IMPORT Handle OpenProcess(Dword, int, Dword);
IMPORT int CloseHandle(Handle);
IMPORT int QueryFullProcessImageNameW(Handle, Dword, Wide *, Dword *);
IMPORT int GetProcessTimes(Handle, FileTime *, FileTime *, FileTime *, FileTime *);
IMPORT int CompareStringOrdinal(const Wide *, int, const Wide *, int, int);
IMPORT void Sleep(Dword);
IMPORT int SetProcessDpiAwarenessContext(Handle);
IMPORT int IsWindowVisible(Handle);
IMPORT int IsWindowEnabled(Handle);
IMPORT int IsIconic(Handle);
IMPORT Handle GetWindow(Handle, Dword);
IMPORT Dword GetWindowThreadProcessId(Handle, Dword *);
IMPORT int EnumWindows(EnumCallback, intptr_t);
IMPORT int GetClientRect(Handle, Rect *);
IMPORT int PostMessageW(Handle, Dword, uintptr_t, intptr_t);

#define PATH_CHARS 1024
#define QUERY_LIMITED_INFORMATION 0x1000
#define GW_OWNER 4
#define WM_MOUSEMOVE 0x0200
#define WM_LBUTTONDOWN 0x0201
#define WM_LBUTTONUP 0x0202
#define WM_RBUTTONDOWN 0x0204
#define WM_RBUTTONUP 0x0205
#define MK_LBUTTON 1
#define MK_RBUTTON 2
#define HOLD_MS 16
#define ROW_TAG 0x52465344u
#define ROW_LIMIT 24
#define TAPPAD_DEBOUNCE_MS 300
#define ROW_STEP_MS 48
#define FRESH_TICKS 200000000ULL
#define KEYBOARD_TAG 0x44534b42u
#define POINTER_TAG 0x44535054u
#define WM_KEYDOWN 0x0100
#define WM_KEYUP 0x0101
#define WM_CHAR 0x0102

typedef struct {
    uint64_t published, deadline;
    Dword width, height;
    double left, top, right, bottom;
    Wide path[PATH_CHARS];
} Request;

typedef struct {
    uint64_t published, deadline;
    Dword tag, kind, value, reserved[7];
    Wide path[PATH_CHARS];
} KeyRequest;

typedef struct {
    uint64_t published, deadline;
    Dword tag, kind, x, y, reserved[6];
    Wide path[PATH_CHARS];
} PointerRequest;

typedef struct {
    uint64_t published, deadline;
    Dword tag, count, width, height;
    double top, bottom;
    uint64_t reserved;
    Wide path[PATH_CHARS];
} RowRequest;

typedef struct { double left, right; } Cell;

_Static_assert(sizeof(RowRequest) == sizeof(Request), "Row header layout");
_Static_assert(sizeof(Cell) == 16, "Row cell layout");

enum PointerAction { MOVE, LEFT_CLICK, RIGHT_CLICK };

_Static_assert(sizeof(Request) == 2104, "Python request layout");
_Static_assert(sizeof(KeyRequest) == sizeof(Request), "Python key request layout");
_Static_assert(sizeof(PointerRequest) == sizeof(Request), "Pointer request layout");

typedef struct {
    const Wide *path;
    Handle window;
    unsigned matches, path_len;
    Dword pid;
    uint64_t created;
    Rect rect;
} Target;

static uint64_t ticks(FileTime t) { return ((uint64_t)t.high << 32) | t.low; }

static int fresh(uint64_t published, uint64_t deadline) {
    FileTime now;
    GetSystemTimeAsFileTime(&now);
    uint64_t t = ticks(now);
    return published <= t && t - published < FRESH_TICKS && t < deadline;
}

static int candidate(Handle window, intptr_t context) {
    Target *target = (Target *)context;
    if (!IsWindowVisible(window)) return 1;
    Dword pid = 0;
    if (!GetWindowThreadProcessId(window, &pid) || !pid) return 1;
    Handle proc = OpenProcess(QUERY_LIMITED_INFORMATION, 0, pid);
    if (!proc) return 1;
    Wide image[PATH_CHARS];
    Dword size = PATH_CHARS;
    FileTime created, exited, kernel, user;
    int matches = QueryFullProcessImageNameW(proc, 0, image, &size)
        && size == target->path_len
        && CompareStringOrdinal(image, (int)size, target->path, (int)target->path_len, 1) == 2;
    int timed = matches && GetProcessTimes(proc, &created, &exited, &kernel, &user);
    CloseHandle(proc);
    if (!matches) return 1;
    if (++target->matches > 1) return 0;
    target->window = window;
    target->pid = pid;
    target->created = timed ? ticks(created) : 0;
    return 1;
}

static int find(const Wide *path, uint64_t published, Target *target) {
    target->path = path;
    target->matches = 0;
    target->path_len = 0;
    while (path[target->path_len]) ++target->path_len;
    if (!EnumWindows(candidate, (intptr_t)target) || target->matches != 1) return 0;
    return target->created && target->created <= published && !GetWindow(target->window, GW_OWNER)
        && !IsIconic(target->window) && IsWindowEnabled(target->window)
        && GetClientRect(target->window, &target->rect);
}

static int same_window(const Target *a, const Target *b) {
    return a->window == b->window && a->pid == b->pid && a->created == b->created;
}

static int same(const Target *a, const Target *b) {
    return same_window(a, b) && a->rect.left == b->rect.left && a->rect.top == b->rect.top
        && a->rect.right == b->rect.right && a->rect.bottom == b->rect.bottom;
}

static int valid_rect(Rect rect) {
    return !rect.left && !rect.top && rect.right > 0 && rect.bottom > 0
        && rect.right <= 32767 && rect.bottom <= 32767;
}

static int client_pixel(double lo, double hi, Dword game, int client) {
    int px = (int)((lo + (hi - lo) / 2 + 0.5) * client / game);
    double center = (px + 0.5) * game / client;
    return px >= 0 && px < client && lo < center && center < hi ? px : -1;
}

static int game_path(const Wide *path) {
    static const Wide suffix[] = u"\\_forever_\\Wow-ARM64.exe";
    if (path[0] != 'Z' || path[1] != ':' || path[2] != '\\' || path[PATH_CHARS - 1]) return 0;
    int length = 0;
    while (path[length]) ++length;
    int end = sizeof(suffix) / sizeof(*suffix) - 1;
    return length >= 2 + end && CompareStringOrdinal(path + length - end, end, suffix, end, 1) == 2;
}

static int post_point(const Target *first, uint64_t published, uint64_t deadline,
                      int x, int y, enum PointerAction action) {
    Target again;
    intptr_t point = ((Dword)y << 16) | (Dword)x;
    if (!find(first->path, published, &again) || !same(first, &again)
            || !fresh(published, deadline)) return 3;
    if (!PostMessageW(first->window, WM_MOUSEMOVE, 0, point)) return 5;
    if (action == MOVE) return 0;
    if (!find(first->path, published, &again) || !same(first, &again)
            || !fresh(published, deadline)) return 3;
    Dword down = action == LEFT_CLICK ? WM_LBUTTONDOWN : WM_RBUTTONDOWN;
    Dword up = action == LEFT_CLICK ? WM_LBUTTONUP : WM_RBUTTONUP;
    Dword state = action == LEFT_CLICK ? MK_LBUTTON : MK_RBUTTON;
    if (!PostMessageW(first->window, down, state, point)) return 5;
    Sleep(HOLD_MS);
    if (!find(first->path, published, &again) || !same(first, &again)
            || !PostMessageW(first->window, up, 0, point)) return 6;
    return 0;
}

static int post_cells(const Wide *path, uint64_t published, uint64_t deadline, Dword width,
                      Dword height, double top, double bottom, const Cell *cells, Dword count) {
    if (!count || count > ROW_LIMIT || !game_path(path) || width < 100 || width > 16384
            || height < 100 || height > 16384 || !(0 <= top && top + 1 < bottom && bottom <= height)
            || !fresh(published, deadline)) return 2;
    Target first;
    if (!SetProcessDpiAwarenessContext((Handle)(intptr_t)-4) || !find(path, published, &first)) return 3;
    int w = first.rect.right, h = first.rect.bottom;
    if (!valid_rect(first.rect)) return 4;
    double shape = (double)w / h - (double)width / height;
    if (shape < -0.02 || shape > 0.02) return 4;
    int y = client_pixel(top, bottom, height, h), x[ROW_LIMIT];
    if (y < 0) return 4;
    for (unsigned i = 0; i < count; ++i) {
        double left = cells[i].left, right = cells[i].right;
        if (!(0 <= left && left + 1 < right && right <= width)) return 2;
        x[i] = client_pixel(left, right, width, w);
        if (x[i] < 0) return 4;
    }
    unsigned at[ROW_LIMIT], elapsed = 0;
    for (unsigned i = 0; i < count; ++i) {
        if (i) {
            unsigned next = elapsed + ROW_STEP_MS;
            for (unsigned j = 0; j < i; ++j)
                if (x[i] == x[j] && next < at[j] + TAPPAD_DEBOUNCE_MS)
                    next = at[j] + TAPPAD_DEBOUNCE_MS;
            Sleep(next - elapsed - HOLD_MS);
            elapsed = next;
        }
        at[i] = elapsed;
        int result = post_point(&first, published, deadline, x[i], y, LEFT_CLICK);
        if (result) return result;
    }
    return 0;
}

static int click(const Request *r) {
    Cell cell = {r->left, r->right};
    return post_cells(r->path, r->published, r->deadline, r->width, r->height,
                      r->top, r->bottom, &cell, 1);
}

static int post_row(const RowRequest *r, const Cell *cells) {
    if (r->tag != ROW_TAG || r->reserved) return 2;
    return post_cells(r->path, r->published, r->deadline, r->width, r->height,
                      r->top, r->bottom, cells, r->count);
}

static int pointer(const PointerRequest *r, Target *bound) {
    if (!game_path(r->path) || r->kind > RIGHT_CLICK || r->x > UINT16_MAX || r->y > UINT16_MAX
            || !fresh(r->published, r->deadline)) return 2;
    for (unsigned i = 0; i < 6; ++i) if (r->reserved[i]) return 2;
    Target first;
    if (!find(r->path, r->published, &first) || (bound->window && !same_window(bound, &first))) return 3;
    if (!valid_rect(first.rect)) return 4;
    int x = (r->x * (first.rect.right - 1) + UINT16_MAX / 2) / UINT16_MAX;
    int y = (r->y * (first.rect.bottom - 1) + UINT16_MAX / 2) / UINT16_MAX;
    *bound = first;
    return post_point(&first, r->published, r->deadline, x, y, r->kind);
}

static int key(const KeyRequest *r) {
    if (!game_path(r->path) || !fresh(r->published, r->deadline)) return 2;
    for (unsigned i = 0; i < 7; ++i) if (r->reserved[i]) return 2;
    Dword value = r->value, scan = 0;
    if (r->kind == 0) {
        if (value < 32 || (value >= 127 && value <= 159) || value > 0x10ffff
                || (value >= 0xd800 && value <= 0xdfff)) return 2;
    } else if (r->kind == 1) {
        if (value == 8) scan = 0x0e;
        else if (value == 9) scan = 0x0f;
        else if (value == 13) scan = 0x1c;
        else if (value == 27) scan = 0x01;
        else return 2;
    } else return 2;
    Target first, again;
    if (!find(r->path, r->published, &first) || !find(r->path, r->published, &again)
            || !same(&first, &again) || !fresh(r->published, r->deadline)) return 3;
    if (r->kind == 1) {
        Dword flags = (scan << 16) | 1;
        if (!PostMessageW(first.window, WM_KEYDOWN, value, flags)) return 5;
        return PostMessageW(first.window, WM_KEYUP, value, flags | 0xc0000000u) ? 0 : 6;
    }
    if (value < 0x10000) return PostMessageW(first.window, WM_CHAR, value, 1) ? 0 : 5;
    value -= 0x10000;
    if (!PostMessageW(first.window, WM_CHAR, 0xd800 | (value >> 10), 1)) return 5;
    return PostMessageW(first.window, WM_CHAR, 0xdc00 | (value & 0x3ff), 1) ? 0 : 5;
}

#ifdef _WIN32
static Handle input_channel(Wide *name) {
    const Wide *p = GetCommandLineW();
    if (*p == '"') { ++p; while (*p && *p != '"') ++p; if (*p) ++p; }
    else while (*p && *p != ' ') ++p;
    while (*p == ' ') ++p;
    if (!*p) return GetStdHandle((Dword)-10);
    int quoted = *p == '"';
    if (quoted) ++p;
    unsigned n = 0;
    while (*p && !(quoted ? *p == '"' : *p == ' ') && n < PATH_CHARS - 1) name[n++] = *p++;
    if (quoted && *p++ != '"') ExitProcess(9);
    while (*p == ' ') ++p;
    if (*p || n < 3 || name[0] != 'Z' || name[1] != ':' || name[2] != '\\') ExitProcess(9);
    name[n] = 0;
    return CreateFileW(name, 0x80000000u, 1, 0, 3, 0, 0);
}

static int read_packet(Handle input, void *packet, Dword size) {
    unsigned char *buf = packet;
    Dword total = 0, count;
    while (total < size) {
        if (!ReadFile(input, buf + total, size - total, &count, 0) || !count) return 0;
        total += count;
    }
    return 1;
}

typedef union { RowRequest row; Request tap; KeyRequest key; PointerRequest pointer; } Packet;

static int channel(Handle input, Wide *name, Packet *request) {
    static const Wide suffix[] = u".ack";
    unsigned n = 0;
    while (name[n]) ++n;
    if (!n || n + sizeof(suffix) / sizeof(*suffix) > PATH_CHARS) return 9;
    for (unsigned i = 0; i < sizeof(suffix) / sizeof(*suffix); ++i) name[n + i] = suffix[i];
    Handle replies = CreateFileW(name, 0x40000000u, 1, 0, 3, 0, 0);
    if (replies == (Handle)(intptr_t)-1) return 9;
    Dword tag = request->key.tag;
    int dpi_ready = tag != POINTER_TAG || SetProcessDpiAwarenessContext((Handle)(intptr_t)-4);
    Target bound = {0};
    unsigned char status;
    do {
        if (request->key.tag != tag) status = 2;
        else if (tag == KEYBOARD_TAG) status = key(&request->key);
        else if (dpi_ready) status = pointer(&request->pointer, &bound);
        else status = 3;
        Dword written;
        if (!WriteFile(replies, &status, 1, &written, 0) || written != 1) status = 9;
    } while (!status && read_packet(input, request, sizeof(*request)));
    CloseHandle(replies);
    return status;
}

void entry(void) {
    Packet request;
    static Wide name[PATH_CHARS];
    Handle input = input_channel(name);
    Dword status = 9;
    if (read_packet(input, &request, sizeof(request))) {
        if (request.key.tag == ROW_TAG) {
            Cell cells[ROW_LIMIT];
            Dword count = request.row.count;
            if (count && count <= ROW_LIMIT && read_packet(input, cells, count * sizeof(Cell)))
                status = post_row(&request.row, cells);
        } else {
            status = request.key.tag == KEYBOARD_TAG || request.key.tag == POINTER_TAG
                ? channel(input, name, &request) : click(&request.tap);
        }
    }
    CloseHandle(input);
    ExitProcess(status);
}
#endif
