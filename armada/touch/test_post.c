#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <uchar.h>

#include "post.c"

static const Wide game[] = u"Z:\\games\\_forever_\\Wow-ARM64.exe";
static const Wide other[] = u"Z:\\other\\_forever_\\Wow-ARM64.exe";
static const Handle wow = (Handle)1;
static const Handle duplicate = (Handle)2;
static const Handle unrelated = (Handle)3;
static uint64_t now, birth;
static int have_wow, have_duplicate, gone_on_move, gone_on_hold, resize_on_move, expire_on_move;
static Dword refused_message;
static Rect area;
static struct { Dword msg; uintptr_t state; intptr_t point; } sent[72];
static unsigned sent_count;

static FileTime filetime(uint64_t n) { return (FileTime){(Dword)n, (Dword)(n >> 32)}; }
void GetSystemTimeAsFileTime(FileTime *out) { *out = filetime(now); }
int IsWindowVisible(Handle window) { return window != 0; }
int IsWindowEnabled(Handle window) { return window != 0; }
int IsIconic(Handle window) { assert(window == wow || window == duplicate); return 0; }
Handle GetWindow(Handle window, Dword mode) {
    assert((window == wow || window == duplicate) && mode == GW_OWNER);
    return 0;
}
Dword GetWindowThreadProcessId(Handle window, Dword *out) { return *out = (Dword)(intptr_t)window; }
Handle OpenProcess(Dword access, int inherit, Dword pid) {
    assert(access == QUERY_LIMITED_INFORMATION && !inherit);
    return (Handle)(intptr_t)pid;
}
int CloseHandle(Handle proc) { return proc != 0; }
int SetProcessDpiAwarenessContext(Handle ctx) { return ctx == (Handle)(intptr_t)-4; }
int QueryFullProcessImageNameW(Handle proc, Dword mode, Wide *out, Dword *n) {
    assert(!mode && *n >= sizeof(game) / sizeof(*game));
    const Wide *path = proc == unrelated ? other : game;
    *n = 0;
    while (path[*n]) { out[*n] = path[*n]; ++*n; }
    out[*n] = 0;
    return 1;
}
int CompareStringOrdinal(const Wide *a, int an, const Wide *b, int bn, int insensitive) {
    assert(insensitive);
    if (bn == -1) { bn = 0; while (b[bn]) ++bn; }
    return an == bn && !memcmp(a, b, (size_t)an * sizeof(*a)) ? 2 : 1;
}
int GetProcessTimes(Handle proc, FileTime *created, FileTime *exited, FileTime *kernel, FileTime *user) {
    assert(proc == wow || proc == duplicate);
    *created = filetime(birth);
    *exited = *kernel = *user = filetime(0);
    return 1;
}
int EnumWindows(EnumCallback callback, intptr_t arg) {
    return callback(unrelated, arg) && (!have_wow || callback(wow, arg)) && (!have_duplicate || callback(duplicate, arg));
}
int GetClientRect(Handle window, Rect *rect) {
    assert(window == wow || window == duplicate);
    *rect = area;
    return 1;
}
int PostMessageW(Handle window, Dword msg, uintptr_t state, intptr_t point) {
    assert(window == wow && have_wow && sent_count < 72);
    if (msg == refused_message) return 0;
    sent[sent_count].msg = msg;
    sent[sent_count].state = state;
    sent[sent_count++].point = point;
    if (msg == WM_MOUSEMOVE && gone_on_move) have_wow = 0;
    if (msg == WM_MOUSEMOVE && resize_on_move) area.right -= 100;
    if (msg == WM_MOUSEMOVE && expire_on_move) now += FRESH_TICKS;
    return 1;
}
void Sleep(Dword ms) {
    now += ms * 10000ULL;
    if (gone_on_hold) have_wow = 0;
}

static Request request(void) {
    Request r = { .published = 1000000000, .deadline = 1010000000, .width = 960, .height = 540,
                  .left = 360, .top = 12, .right = 366, .bottom = 14 };
    memcpy(r.path, game, sizeof(game));
    now = r.published + 1000000;
    birth = r.published - 1000000;
    area = (Rect){0, 0, 1920, 1080};
    have_wow = 1;
    have_duplicate = gone_on_move = gone_on_hold = resize_on_move = expire_on_move = 0;
    refused_message = sent_count = 0;
    return r;
}

static void test_pointer(void) {
    Request r = request();
    PointerRequest p = { .published = r.published, .deadline = r.deadline,
                         .tag = POINTER_TAG, .kind = MOVE, .x = 65535, .y = 0 };
    memcpy(p.path, game, sizeof(game));
    Target bound = {0};
    assert(pointer(&p, &bound) == 0 && sent_count == 1);
    assert(sent[0].msg == 0x200 && sent[0].state == 0 && sent[0].point == 1919);

    request(); area = (Rect){0, 0, 1280, 720}; p.kind = LEFT_CLICK; p.x = 32768; p.y = 32768;
    assert(pointer(&p, &bound) == 0 && sent_count == 3);
    assert(sent[0].msg == 0x200 && sent[1].msg == 0x201 && sent[2].msg == 0x202);
    assert(sent[0].state == 0 && sent[1].state == 1 && sent[2].state == 0);
    for (unsigned i = 0; i < 3; ++i) assert(sent[i].point == (360 << 16 | 640));

    request(); p.kind = RIGHT_CLICK; p.x = 0; p.y = 65535;
    assert(pointer(&p, &bound) == 0 && sent_count == 3);
    assert(sent[0].msg == 0x200 && sent[1].msg == 0x204 && sent[2].msg == 0x205);
    assert(sent[0].state == 0 && sent[1].state == 2 && sent[2].state == 0);
    for (unsigned i = 0; i < 3; ++i) assert(sent[i].point == (1079 << 16));

    request(); have_wow = 0;
    assert(pointer(&p, &bound) == 3 && sent_count == 0);
    request(); have_duplicate = 1;
    assert(pointer(&p, &bound) == 3 && sent_count == 0);
    have_wow = 0;
    assert(pointer(&p, &bound) == 3 && sent_count == 0);
    request(); ++birth;
    assert(pointer(&p, &bound) == 3 && sent_count == 0);
    request(); now = p.deadline;
    assert(pointer(&p, &bound) == 2 && sent_count == 0);
    request(); p.x = 65536;
    assert(pointer(&p, &bound) == 2 && sent_count == 0);
    p.x = 0; p.kind = 3;
    assert(pointer(&p, &bound) == 2 && sent_count == 0);
    p.kind = RIGHT_CLICK; p.reserved[5] = 1;
    assert(pointer(&p, &bound) == 2 && sent_count == 0);
    p.reserved[5] = 0; area.right = 0;
    assert(pointer(&p, &bound) == 4 && sent_count == 0);

    request(); expire_on_move = 1;
    assert(pointer(&p, &bound) == 3 && sent_count == 1 && sent[0].msg == WM_MOUSEMOVE);
    request(); gone_on_hold = 1;
    assert(pointer(&p, &bound) == 6 && sent_count == 2 && sent[1].msg == WM_RBUTTONDOWN);
    request(); refused_message = WM_RBUTTONUP;
    assert(pointer(&p, &bound) == 6 && sent_count == 2);
}

static void test_sequence(void) {
    Request r = request();
    RowRequest row = { .published = r.published, .deadline = r.deadline, .tag = ROW_TAG,
                       .count = 3, .width = r.width, .height = r.height, .top = r.top, .bottom = r.bottom };
    memcpy(row.path, game, sizeof(game));
    Cell cells[] = {{360, 366}, {366, 372}, {360, 366}};
    uint64_t start = now;
    assert(post_row(&row, cells) == 0 && sent_count == 9);
    assert(sent[1].point == (27 << 16 | 727) && sent[4].point == (27 << 16 | 739));
    assert(sent[7].point == sent[1].point && now - start > 2500000);
    request(); cells[2].right = 1200;
    assert(post_row(&row, cells) == 2 && !sent_count);
    cells[2].right = 366; row.count = 25;
    assert(post_row(&row, cells) == 2 && !sent_count);
    row.count = 3; row.deadline = now + 200000;
    assert(post_row(&row, cells) != 0 && sent_count == 3);
    request(); row.deadline = r.deadline; resize_on_move = 1;
    assert(post_row(&row, cells) == 3 && sent_count == 1);
}

int main(void) {
    test_sequence();
    Request r = request();
    assert(click(&r) == 0 && sent_count == 3);
    assert(sent[0].msg == 0x200 && sent[1].msg == 0x201 && sent[2].msg == 0x202);
    assert(sent[0].state == 0 && sent[1].state == 1 && sent[2].state == 0);
    for (unsigned i = 0; i < 3; ++i) assert(sent[i].point == (27 << 16 | 727));

    r = request(); have_wow = 0;
    assert(click(&r) == 3 && sent_count == 0);
    r = request(); have_duplicate = 1;
    assert(click(&r) == 3 && sent_count == 0);
    r = request(); birth = r.published + 1;
    assert(click(&r) == 3 && sent_count == 0);
    r = request(); now = r.deadline;
    assert(click(&r) == 2 && sent_count == 0);
    r = request(); area.right = 1240;
    assert(click(&r) == 4 && sent_count == 0);
    r = request(); area.right = 480; area.bottom = 270; r.top = 12.9; r.bottom = 14.9;
    assert(click(&r) == 4 && sent_count == 0);
    r = request(); gone_on_move = 1;
    assert(click(&r) == 3 && sent_count == 1 && sent[0].msg == WM_MOUSEMOVE);
    r = request(); resize_on_move = 1;
    assert(click(&r) == 3 && sent_count == 1);
    r = request(); gone_on_hold = 1;
    assert(click(&r) == 6 && sent_count == 2 && sent[1].msg == WM_LBUTTONDOWN);
    r = request(); refused_message = WM_LBUTTONUP;
    assert(click(&r) == 6 && sent_count == 2);
    r = request();
    KeyRequest k = { .published = r.published, .deadline = r.deadline, .tag = KEYBOARD_TAG, .value = 'A' };
    memcpy(k.path, game, sizeof(game));
    assert(key(&k) == 0 && sent_count == 1 && sent[0].msg == WM_CHAR && sent[0].state == 'A');
    r = request(); k.value = 0x1f600;
    assert(key(&k) == 0 && sent_count == 2 && sent[0].state == 0xd83d && sent[1].state == 0xde00);
    r = request(); k.kind = 1; k.value = 8;
    assert(key(&k) == 0 && sent_count == 2 && sent[0].msg == WM_KEYDOWN && sent[1].msg == WM_KEYUP);
    r = request(); k.value = 27;
    assert(key(&k) == 0 && sent_count == 2);
    assert(sent[0].msg == WM_KEYDOWN && sent[0].state == 27 && sent[0].point == 0x00010001);
    assert(sent[1].msg == WM_KEYUP && sent[1].state == 27 && sent[1].point == 0xc0010001);
    r = request(); have_duplicate = 1;
    assert(key(&k) == 3 && sent_count == 0);
    r = request(); now = k.deadline;
    assert(key(&k) == 2 && sent_count == 0);
    r = request(); k.value = 32;
    assert(key(&k) == 2 && sent_count == 0);
    test_pointer();
    puts("post helper: all scenarios passed");
}
