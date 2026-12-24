// Menu-bar app mode of the macOS host: status item, pairing dialog, log file, launch at login.
// The CLI host uses none of this; it is used when the binary runs from "ShowMyScreen Host.app".
#import <AppKit/AppKit.h>
#import <IOKit/IOKitLib.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#include <stdatomic.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <unistd.h>
#import <ApplicationServices/ApplicationServices.h>
#import <ServiceManagement/ServiceManagement.h>

static BOOL ipd_ru(void) {
    NSString *lang = NSLocale.preferredLanguages.firstObject ?: @"en";
    return [lang hasPrefix:@"ru"];
}

static NSString *T(NSString *en, NSString *ru) { return ipd_ru() ? ru : en; }

static NSString *gLogPath;

// Rust side (macos.rs): knock on an iPad, pairing state, this computer's Bonjour id.
extern void ipd_rust_knock(const char *addr, uint16_t port, const char *name);
extern int ipd_rust_is_paired(const char *id);
extern void ipd_rust_my_id(char *buf, size_t len);
extern void ipd_rust_devices(void *ctx, void (*each)(void *ctx, const char *id, const char *name));
extern void ipd_rust_forget(const char *id);
extern void ipd_rust_shown(void *ctx, void (*each)(void *ctx, const char *id, const char *name, int wifi));
extern void ipd_rust_resting(void *ctx, void (*each)(void *ctx, const char *id, const char *name, int link));
extern void ipd_rust_end(const char *id);
extern int ipd_rust_wake_cable(const char *id);
extern uint8_t ipd_rust_audio_mode(void);
extern void ipd_rust_set_audio_mode(uint8_t mode);
extern uint8_t ipd_rust_display_mode(void);
extern void ipd_rust_set_display_mode(uint8_t mode);
extern void ipd_rust_mirror_screen(const char *key);
extern uint32_t ipd_rust_mirror_target(void);
extern uint32_t ipd_mac_virtual_id(void);
extern void ipd_mac_screen_key(uint32_t display, char *out, size_t outLen);
extern uint8_t ipd_rust_input_lock(void);
extern void ipd_rust_set_view_only(uint8_t on);
extern int ipd_rust_update(char *version, size_t versionLen, char *page, size_t pageLen);
extern int ipd_rust_update_now(void);
extern uint8_t ipd_rust_update_check(void);
extern void ipd_rust_set_update_check(uint8_t on);

/// Sends stdout and stderr to the log file (the host's messages go to stderr); keeps one old file.
// Sends stdout and stderr to `path` (appending); `shown` is what "Show Log" opens. Called at start and at
// every midnight (the log is one file a day, see logfiles.rs): dup2 swaps the file in one step, so lines
// written by other threads meanwhile land in the old file or the new one, none is lost.
int ipd_mac_redirect_log(const char *path, const char *shown) {
    gLogPath = [NSString stringWithUTF8String:shown];
    int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd < 0) return -1;
    int ok = dup2(fd, STDERR_FILENO) >= 0 && dup2(fd, STDOUT_FILENO) >= 0;
    close(fd);
    if (!ok) return -1;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ setvbuf(stderr, NULL, _IOLBF, 0); setvbuf(stdout, NULL, _IOLBF, 0); });
    return 0;
}

/// 1 when this process may capture the screen (Screen Recording granted).
int ipd_mac_capture_allowed(void) {
    return CGPreflightScreenCaptureAccess() ? 1 : 0;
}

/// Asks macOS for Screen Recording and Accessibility up front, so the prompts appear when the app
/// is first opened rather than when an iPad connects. System Audio Recording is asked on first use.
void ipd_mac_request_permissions(void) {
    if (!CGPreflightScreenCaptureAccess()) {
        fprintf(stderr, "Screen Recording not granted yet — asking\n");
        CGRequestScreenCaptureAccess();
    }
    NSDictionary *opts = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
    if (!AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts)) {
        fprintf(stderr, "Accessibility not granted yet — touches cannot move the cursor until it is\n");
    }
}

@interface IPDMenu : NSObject <NSMenuDelegate, NSNetServiceBrowserDelegate, NSNetServiceDelegate>
@property(strong) NSStatusItem *item;
@property(strong) NSMenuItem *status;
@property(strong) NSMenuItem *update;
@property(strong) NSAlert *updateWindow;
@property(copy) NSString *updatePage;
@property BOOL asking;
@property(strong) NSMenuItem *login;
@property(strong) NSMenuItem *permissions;
@property(strong) NSMenuItem *showOn;
@property(strong) NSMenuItem *sound;
@property(strong) NSMenuItem *mode;
@property(strong) NSMenuItem *viewOnly;
@property(strong) NSMenuItem *trusted;
@property(strong) NSNetServiceBrowser *browser;
@property(strong) NSMutableArray<NSNetService *> *ipads; // iPads announcing _ipad-display._tcp
@property(strong) NSMutableDictionary<NSString *, NSData *> *txt; // latest TXT record per iPad name
@property(strong) NSMutableDictionary<NSString *, NSString *> *addresses; // its IPv4 addresses, with commas between
@property(copy) NSString *note; // said in place of the number of devices until the next connection: an error, a knock
@end

static IPDMenu *gMenu;

@implementation IPDMenu

- (void)setup {
    self.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSImage *img = [NSImage imageWithSystemSymbolName:@"ipad.landscape" accessibilityDescription:@"ShowMyScreen"];
    img.template = YES;
    self.item.button.image = img;
    self.item.button.toolTip = @"ShowMyScreen";

    NSMenu *m = [NSMenu new];
    m.delegate = self;
    m.autoenablesItems = NO;
    self.status = [m addItemWithTitle:@"" action:nil keyEquivalent:@""];
    self.status.enabled = NO;
    self.permissions = [m addItemWithTitle:T(@"Grant Permissions…", @"Выдать разрешения…") action:@selector(openPermissions) keyEquivalent:@""];
    self.permissions.target = self;
    [m addItem:NSMenuItem.separatorItem];
    NSMenuItem *(^list)(NSString *) = ^(NSString *title) {
        NSMenuItem *i = [m addItemWithTitle:title action:nil keyEquivalent:@""];
        i.submenu = [NSMenu new];
        i.submenu.autoenablesItems = NO;
        return i;
    };
    self.showOn = list(T(@"Show On…", @"Трансляция на…"));
    self.sound = list(T(@"Sound…", @"Звук…"));
    self.mode = list(T(@"Display Mode…", @"Режим трансляции…"));
    // input from the iPad off (view only); the iPad cannot lift this lock, while this item lifts the iPad's own as well
    self.viewOnly = [m addItemWithTitle:T(@"Block Input from Devices", @"Блокировать ввод с устройств") action:@selector(toggleViewOnly) keyEquivalent:@""];
    self.viewOnly.target = self;
    [m addItem:NSMenuItem.separatorItem];
    self.trusted = list(T(@"Trusted Devices", @"Доверенные устройства"));
    NSMenuItem *log = [m addItemWithTitle:T(@"Open Log", @"Открыть журнал") action:@selector(openLog) keyEquivalent:@""];
    log.target = self;
    self.login = [m addItemWithTitle:T(@"Open at Login", @"Открывать при входе") action:@selector(toggleLogin) keyEquivalent:@""];
    self.login.target = self;
    self.update = [m addItemWithTitle:@"" action:@selector(checkUpdate) keyEquivalent:@""];
    self.update.target = self;
    [m addItem:NSMenuItem.separatorItem];
    NSMenuItem *quit = [m addItemWithTitle:T(@"Quit ShowMyScreen", @"Завершить ShowMyScreen") action:@selector(terminate:) keyEquivalent:@"q"];
    quit.target = NSApp;
    self.item.menu = m;
    [self setCount];

    self.ipads = [NSMutableArray array];
    self.txt = [NSMutableDictionary dictionary];
    self.addresses = [NSMutableDictionary dictionary];
    self.browser = [NSNetServiceBrowser new];
    self.browser.delegate = self;
    [self.browser searchForServicesOfType:@"_ipad-display._tcp." inDomain:@"local."];
}

// ---------- iPads on the network ----------

- (void)netServiceBrowser:(NSNetServiceBrowser *)b didFindService:(NSNetService *)s moreComing:(BOOL)more {
    for (NSNetService *o in self.ipads) if ([o.name isEqualToString:s.name]) return;
    [self.ipads addObject:s];
    s.delegate = self;
    [s resolveWithTimeout:5];   // the address, port and TXT record
    [s startMonitoring];        // the TXT record changes as the iPad connects and disconnects
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)b didRemoveService:(NSNetService *)s moreComing:(BOOL)more {
    for (NSNetService *o in [self.ipads copy]) {
        if ([o.name isEqualToString:s.name]) { [o stopMonitoring]; [o stop]; [self.ipads removeObject:o]; [self.txt removeObjectForKey:o.name]; [self.addresses removeObjectForKey:o.name]; }
    }
}

// The TXT record changes with every connect and disconnect; NSNetService.TXTRecordData keeps the one from
// the resolve, so the latest is kept here.
- (void)netService:(NSNetService *)s didUpdateTXTRecordData:(NSData *)data {
    if (data) self.txt[s.name] = data;
}
- (void)netServiceDidResolveAddress:(NSNetService *)s {
    if (s.TXTRecordData && !self.txt[s.name]) self.txt[s.name] = s.TXTRecordData;
    NSString *a = ipv4(s);
    if (a.length) self.addresses[s.name] = a; // kept here: a new resolve starts with none
}

static NSString *txtValue(NSNetService *s, NSString *key) {
    NSData *txt = gMenu.txt[s.name] ?: s.TXTRecordData;
    NSData *v = txt ? [NSNetService dictionaryFromTXTRecordData:txt][key] : nil;
    return v ? [[NSString alloc] initWithData:v encoding:NSUTF8StringEncoding] : nil;
}

// The IPv4 addresses of a resolved service, with commas between: one on the cable has two, and that of the cable is dead
// without it (knock.rs picks).
static NSString *ipv4(NSNetService *s) {
    NSMutableArray *all = [NSMutableArray array];
    for (NSData *d in s.addresses) {
        const struct sockaddr *sa = d.bytes;
        if (d.length >= sizeof(struct sockaddr_in) && sa->sa_family == AF_INET) {
            char buf[INET_ADDRSTRLEN];
            if (inet_ntop(AF_INET, &((const struct sockaddr_in *)sa)->sin_addr, buf, sizeof buf)) [all addObject:@(buf)];
        }
    }
    return [all componentsJoinedByString:@","];
}

// ---------- the devices shown on ----------

// id, name and link (1 Wi-Fi, 0 cable, -1 on the cable and left alone)
static void addShown(void *ctx, const char *cid, const char *cname, int link) {
    NSString *id_ = [NSString stringWithUTF8String:cid], *name = [NSString stringWithUTF8String:cname];
    if (id_ && name) [(__bridge NSMutableArray *)ctx addObject:@[id_, name, @(link)]];
}
static NSArray<NSArray *> *devicesFrom(void (*list)(void *, void (*)(void *, const char *, const char *, int))) {
    NSMutableArray *a = [NSMutableArray array];
    list((__bridge void *)a, addShown);
    return a;
}

- (NSMenuItem *)add:(NSString *)title to:(NSMenu *)menu action:(SEL)action checked:(BOOL)checked {
    NSMenuItem *i = [menu addItemWithTitle:title action:action keyEquivalent:@""];
    i.target = self;
    i.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    return i;
}

// The devices shown on now come first, checked: a click disconnects one. Then the others: one that rests on the cable, those
// found on the network. A session at a time so far (hub.rs): the others are grey meanwhile.
- (void)fillShowOn {
    NSMenu *sub = self.showOn.submenu;
    [sub removeAllItems];
    char me[64] = {0};
    ipd_rust_my_id(me, sizeof me);
    NSString *myId = @(me);
    NSArray<NSArray *> *shown = devicesFrom(ipd_rust_shown);
    NSMutableSet *listed = [NSMutableSet set];
    const BOOL free = NSApp.modalWindow == nil; // another question is open: one at a time
    for (NSArray *d in shown) {
        NSMenuItem *it = [self add:[NSString stringWithFormat:@"%@ — %@", d[1], [d[2] intValue] ? @"Wi-Fi" : T(@"cable", @"кабель")]
                                to:sub action:@selector(disconnect:) checked:YES];
        it.representedObject = d;
        it.enabled = free;
        [listed addObject:d[0]];
    }
    for (NSArray *d in devicesFrom(ipd_rust_resting)) {
        if ([listed containsObject:d[0]]) continue;
        NSMenuItem *it = [self add:[NSString stringWithFormat:T(@"%@ — on the cable", @"%@ — на кабеле"), d[1]] to:sub action:@selector(wakeCable:) checked:NO];
        it.representedObject = d;
        it.enabled = !shown.count;
        [listed addObject:d[0]];
    }
    NSArray *sorted = [self.ipads sortedArrayUsingComparator:^NSComparisonResult(NSNetService *x, NSNetService *y) { return [x.name compare:y.name]; }];
    for (NSNetService *s in sorted) {
        NSString *idHex = txtValue(s, @"id"), *at = txtValue(s, @"at"), *atName = txtValue(s, @"atn");
        if (idHex && [listed containsObject:idHex]) continue;
        BOOL here = at.length && myId.length && [at isEqualToString:myId]; // about to start, or just over
        NSString *state;
        if (here) state = T(@"connected to this Mac", @"подключено к этому Mac");
        else if (at.length) state = [NSString stringWithFormat:T(@"connected to “%@”", @"подключено к «%@»"), atName.length ? atName : @"?"];
        else if (idHex) state = T(@"free", @"свободно");
        else state = nil; // an older app that does not tell
        NSMutableArray *parts = [NSMutableArray array];
        if (state) [parts addObject:state];
        if (idHex && !ipd_rust_is_paired(idHex.UTF8String)) [parts addObject:T(@"new", @"новое")];
        NSMenuItem *it = [self add:parts.count ? [NSString stringWithFormat:@"%@ — %@", s.name, [parts componentsJoinedByString:@" · "]] : s.name
                                to:sub action:@selector(knock:) checked:NO];
        it.representedObject = s;
        it.enabled = !shown.count && !here && self.addresses[s.name] && s.port > 0;
    }
    if (!sub.numberOfItems) [self add:T(@"No devices on the network", @"Нет устройств в сети") to:sub action:nil checked:NO].enabled = NO;
    [sub addItem:NSMenuItem.separatorItem];
    [self add:T(@"Disconnect All…", @"Отключить все…") to:sub action:@selector(disconnect:) checked:NO].enabled = shown.count && free;
}

- (void)wakeCable:(NSMenuItem *)it { ipd_rust_wake_cable([it.representedObject[0] UTF8String]); }

// One device, or all of them (no representedObject).
- (void)disconnect:(NSMenuItem *)it {
    NSArray *d = it.representedObject;
    NSAlert *a = [NSAlert new];
    a.messageText = d ? [NSString stringWithFormat:T(@"Disconnect “%@”?", @"Отключить «%@»?"), d[1]] : T(@"Disconnect all devices?", @"Отключить все устройства?");
    a.informativeText = d ? T(@"It will not come back by itself: connect it again from this menu or from the device.",
                              @"Само устройство не вернётся: подключить его снова можно из этого меню или с самого устройства.")
                          : T(@"They will not come back by themselves: connect them again from this menu or from the devices.",
                              @"Сами они не вернутся: подключить их снова можно из этого меню или с самих устройств.");
    if (askDestructive(a, T(@"Disconnect", @"Отключить"))) ipd_rust_end(d ? [d[0] UTF8String] : "");
}

// Return does not do it by accident; Esc cancels in every language.
static BOOL askDestructive(NSAlert *a, NSString *yes) {
    NSButton *b = [a addButtonWithTitle:yes];
    b.hasDestructiveAction = YES;
    b.keyEquivalent = @"";
    [a addButtonWithTitle:T(@"Cancel", @"Отмена")].keyEquivalent = @"\033";
    [NSApp activateIgnoringOtherApps:YES];
    return [a runModal] == NSAlertFirstButtonReturn;
}

// The sound plays on this computer or on devices, never on both: a device picked silences the computer, the last one
// taken off gives the sound back to it. The devices have the same switch; kept for the next session too.
- (void)fillSound {
    NSMenu *sub = self.sound.submenu;
    [sub removeAllItems];
    const BOOL away = ipd_rust_audio_mode() == 1;
    [self add:T(@"This Computer", @"Этот компьютер") to:sub action:@selector(soundToComputer) checked:!away];
    [sub addItem:NSMenuItem.separatorItem];
    NSArray<NSArray *> *shown = devicesFrom(ipd_rust_shown);
    for (NSArray *d in shown) [self add:d[1] to:sub action:@selector(soundOnDevice:) checked:away];
    if (!shown.count) [self add:T(@"Device", @"Устройство") to:sub action:@selector(soundOnDevice:) checked:away];
}

- (void)knock:(NSMenuItem *)it {
    NSNetService *s = it.representedObject;
    NSString *addr = self.addresses[s.name];
    if (!addr) return;
    ipd_rust_knock(addr.UTF8String, (uint16_t)s.port, s.name.UTF8String);
}

// ---------- paired iPads ----------

static void addDevice(void *ctx, const char *cid, const char *cname) {
    NSString *id_ = [NSString stringWithUTF8String:cid], *name = [NSString stringWithUTF8String:cname];
    if (!id_ || !name) return;
    NSMenuItem *it = [(__bridge NSMenu *)ctx addItemWithTitle:[NSString stringWithFormat:T(@"Forget “%@”…", @"Забыть «%@»…"), name]
                                                       action:@selector(forget:) keyEquivalent:@""];
    it.target = gMenu;
    it.representedObject = @[id_, name];
    it.enabled = !NSApp.modalWindow; // another question is open: one at a time
}

- (void)fillTrusted {
    [self.trusted.submenu removeAllItems];
    ipd_rust_devices((__bridge void *)self.trusted.submenu, addDevice);
    self.trusted.hidden = self.trusted.submenu.numberOfItems == 0;
}

- (void)forget:(NSMenuItem *)it {
    NSArray<NSString *> *device = it.representedObject;
    NSAlert *a = [NSAlert new];
    a.messageText = [NSString stringWithFormat:T(@"Forget “%@”?", @"Забыть «%@»?"), device[1]];
    a.informativeText = T(@"Connecting over Wi-Fi will need pairing again: forget this computer on the device too, so that it asks for the code. The cable needs no pairing.",
                          @"Для подключения по Wi-Fi потребуется повторное сопряжение: забудьте этот компьютер и на устройстве, чтобы оно спросило код. По кабелю сопряжение не нужно.");
    if (askDestructive(a, T(@"Forget", @"Забыть"))) ipd_rust_forget(device[0].UTF8String);
}

- (void)setCount {
    const NSUInteger n = devicesFrom(ipd_rust_shown).count;
    self.status.title = self.note ?: [NSString stringWithFormat:T(@"Devices connected: %lu", @"Подключено устройств: %lu"), (unsigned long)n];
    self.item.button.appearsDisabled = !n;
}

- (BOOL)allGranted {
    return CGPreflightScreenCaptureAccess() && AXIsProcessTrusted();
}

- (void)menuNeedsUpdate:(NSMenu *)menu {
    if (menu != self.item.menu) return;
    [self fillShowOn];
    [self fillTrusted];
    for (NSNetService *s in self.ipads) [s resolveWithTimeout:5]; // the addresses change with the cable and the network
    [self fillUpdate];
    self.permissions.hidden = [self allGranted];
    [self setCount];
    [self fillSound];
    [self fillMode];
    uint8_t lock = ipd_rust_input_lock(); // a dash: locked on the device only
    self.viewOnly.state = lock & 2 ? NSControlStateValueOn : lock & 1 ? NSControlStateValueMixed : NSControlStateValueOff;
    if (@available(macOS 13.0, *)) {
        self.login.state = SMAppService.mainAppService.status == SMAppServiceStatusEnabled ? NSControlStateValueOn : NSControlStateValueOff;
    } else {
        self.login.hidden = YES;
    }
}

// One item for all of it: it asks now, or names the release that is out. The answer comes in a window, which also has
// the switch for asking once a day. The window is not modal: it may stay open while iPads connect and pair.
static NSString *newVersion(NSString **page) {
    char v[32], p[160];
    if (!ipd_rust_update(v, sizeof v, p, sizeof p)) return nil;
    if (page) *page = @(p);
    return @(v);
}

- (void)fillUpdate {
    NSString *v = newVersion(NULL);
    self.update.title = self.asking ? T(@"Checking for Updates…", @"Проверяю обновления…")
                      : v ? [NSString stringWithFormat:T(@"Version %@ Is Out…", @"Вышла версия %@…"), v]
                          : T(@"Check for Updates…", @"Проверить обновления…");
    self.update.enabled = !self.asking;
}

- (void)checkUpdate {
    if (newVersion(NULL)) { [self tellUpdate:YES]; return; }
    self.asking = YES;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        BOOL answered = ipd_rust_update_now() != 0;
        dispatch_async(dispatch_get_main_queue(), ^{
            self.asking = NO;
            [self tellUpdate:answered];
        });
    });
}

- (void)tellUpdate:(BOOL)answered {
    NSString *page, *v = newVersion(&page), *ours = NSBundle.mainBundle.infoDictionary[@"CFBundleShortVersionString"] ?: @"?";
    [self.updateWindow.window orderOut:nil];
    NSAlert *a = self.updateWindow = [NSAlert new];
    a.messageText = v ? [NSString stringWithFormat:T(@"Version %@ is out", @"Вышла версия %@"), v]
                  : answered ? T(@"You have the latest version", @"У вас последняя версия")
                             : T(@"Could not check for updates", @"Не удалось проверить обновления");
    a.informativeText = v || answered ? [NSString stringWithFormat:T(@"This is ShowMyScreen %@.", @"Сейчас стоит ShowMyScreen %@."), ours]
                                      : T(@"GitHub did not answer. Try again later.", @"GitHub не ответил. Попробуйте позже.");
    if (v) {
        NSButton *open = [a addButtonWithTitle:T(@"Open Page", @"Открыть страницу")];
        open.target = self; // not run modally: the buttons do their work themselves
        open.action = @selector(openUpdate);
        self.updatePage = page;
    }
    NSButton *close = [a addButtonWithTitle:v ? T(@"Later", @"Позже") : @"OK"];
    close.target = a.window;
    close.action = @selector(orderOut:);
    a.showsSuppressionButton = YES;
    a.suppressionButton.title = T(@"Check once a day", @"Проверять раз в день");
    a.suppressionButton.state = ipd_rust_update_check() ? NSControlStateValueOn : NSControlStateValueOff;
    a.suppressionButton.target = self;
    a.suppressionButton.action = @selector(toggleUpdates:);
    [a layout];
    [a.window center];
    [NSApp activateIgnoringOtherApps:YES];
    [a.window makeKeyAndOrderFront:nil];
}

- (void)openUpdate {
    [self.updateWindow.window orderOut:nil];
    NSURL *page = [NSURL URLWithString:self.updatePage];
    if (page) [NSWorkspace.sharedWorkspace openURL:page];
}
- (void)toggleUpdates:(NSButton *)b { ipd_rust_set_update_check(b.state == NSControlStateValueOn); }

- (void)soundToComputer { ipd_rust_set_audio_mode(0); }
- (void)soundOnDevice:(NSMenuItem *)it { ipd_rust_set_audio_mode(it.state == NSControlStateValueOn ? 0 : 1); }
- (void)screenToSecond { ipd_rust_set_display_mode(0); }
- (void)screenToMirror { ipd_rust_set_display_mode(1); }
- (void)screenPicked:(NSMenuItem *)i { ipd_rust_mirror_screen([i.representedObject UTF8String]); }

// What the devices show (they have the same switch; the last switch wins); kept for the next session too. With several
// screens there is one item for each (the devices' own virtual display is not one).
- (void)fillMode {
    NSMenu *sub = self.mode.submenu;
    [sub removeAllItems];
    const BOOL mirror = ipd_rust_display_mode() == 1;
    [self add:T(@"Second Display", @"Второй монитор") to:sub action:@selector(screenToSecond) checked:!mirror];
    NSMutableArray<NSMenuItem *> *screens = [NSMutableArray array];
    uint32_t virt = ipd_mac_virtual_id(), shown = ipd_rust_mirror_target();
    for (NSScreen *s in NSScreen.screens) {
        uint32_t did = [s.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        char key[40];
        ipd_mac_screen_key(did, key, sizeof key);
        if (did == virt || !key[0]) continue;
        NSMenuItem *i = [[NSMenuItem alloc] initWithTitle:s.localizedName action:@selector(screenPicked:) keyEquivalent:@""];
        i.target = self;
        i.representedObject = @(key);
        i.state = mirror && did == shown ? NSControlStateValueOn : NSControlStateValueOff;
        [screens addObject:i];
    }
    if (screens.count < 2) {
        [self add:T(@"Mirror This Computer's Screen", @"Повтор экрана компьютера") to:sub action:@selector(screenToMirror) checked:mirror];
        return;
    }
    [sub addItem:NSMenuItem.separatorItem];
    [self add:T(@"Mirror a Screen", @"Повтор экрана") to:sub action:nil checked:NO].enabled = NO;
    for (NSMenuItem *i in screens) [sub addItem:i];
}
- (void)toggleViewOnly { ipd_rust_set_view_only(ipd_rust_input_lock() ? 0 : 1); }

- (void)openPermissions {
    NSString *pane = !CGPreflightScreenCaptureAccess() ? @"Privacy_ScreenCapture" : @"Privacy_Accessibility";
    NSString *url = [@"x-apple.systempreferences:com.apple.preference.security?" stringByAppendingString:pane];
    [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:url]];
}

- (void)openLog {
    if (gLogPath) [NSWorkspace.sharedWorkspace openURL:[NSURL fileURLWithPath:gLogPath]];
}

- (void)toggleLogin {
    if (@available(macOS 13.0, *)) {
        SMAppService *s = SMAppService.mainAppService;
        NSError *e = nil;
        BOOL ok = s.status == SMAppServiceStatusEnabled ? [s unregisterAndReturnError:&e] : [s registerAndReturnError:&e];
        if (!ok) fprintf(stderr, "open at login: %s\n", e.localizedDescription.UTF8String);
        else fprintf(stderr, "open at login: %s\n", s.status == SMAppServiceStatusEnabled ? "on" : "off");
    }
}

@end

/// Runs the app on the main thread with a menu-bar item; never returns.
void ipd_mac_run_app(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
        gMenu = [IPDMenu new];
        [gMenu setup];
        [NSApp run];
    }
    exit(0);
}

/// state 0: waiting, 1: connected (device, link), 2: error (message in device), 3: knocking on device,
/// 4: device stayed with another computer, 5: device unreachable. Any thread.
void ipd_mac_set_status(int state, const char *device, const char *link) {
    NSString *d = device && *device ? [NSString stringWithUTF8String:device] : T(@"The device", @"Устройство");
    dispatch_async(dispatch_get_main_queue(), ^{
        gMenu.note = state == 2 ? [NSString stringWithFormat:T(@"Error: %@", @"Ошибка: %@"), d]
                   : state == 3 ? [NSString stringWithFormat:T(@"Knocking on “%@”…", @"Стучусь в «%@»…"), d]
                   : state == 4 ? [NSString stringWithFormat:T(@"“%@” stayed with another computer", @"«%@»: осталось на другом компьютере"), d]
                   : state == 5 ? [NSString stringWithFormat:T(@"“%@” did not answer", @"«%@» не отвечает"), d]
                                : nil;
        [gMenu setCount];
    });
}

/// Pairing confirmation for a new device; blocks the calling (session) thread. 1 = pair. `over` set by another
/// thread takes the question away (the iPad said no, or left).
int ipd_mac_ask_pairing(const char *peer, const char *code, const atomic_bool *over) {
    NSString *p = [NSString stringWithUTF8String:peer];
    NSString *c = [NSString stringWithUTF8String:code];
    __block NSModalResponse r = NSAlertSecondButtonReturn;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSAlert *a = [NSAlert new];
        a.messageText = [NSString stringWithFormat:T(@"Pair with “%@”?", @"Сопрячь с «%@»?"), p];
        a.informativeText = [NSString stringWithFormat:T(@"Code: %@\n\nType it in on the device. Pair only if you are connecting it now.",
                                                         @"Код: %@\n\nВведите его на устройстве. Сопрягайте, только если сейчас подключаете его."), c];
        [a addButtonWithTitle:T(@"Pair", @"Сопрячь")];
        [a addButtonWithTitle:T(@"Cancel", @"Отмена")];
        [NSApp activateIgnoringOtherApps:YES];
        // No answer within 110 s is a no: the handshake gives up after 120 s (secure.rs HANDSHAKE_TIMEOUT),
        // and a dialog left open would refuse every later pairing request (one at a time).
        const CFAbsoluteTime until = CFAbsoluteTimeGetCurrent() + 110;
        NSTimer *t = [NSTimer timerWithTimeInterval:0.2 repeats:YES block:^(NSTimer *x) {
            if (NSApp.modalWindow != a.window) return; // abortModal ends the question on top, which is another one
            if (atomic_load(over) || CFAbsoluteTimeGetCurrent() > until) [NSApp abortModal];
        }];
        [NSRunLoop.currentRunLoop addTimer:t forMode:NSModalPanelRunLoopMode];
        r = [a runModal];
        [t invalidate];
        [a.window orderOut:nil];
    });
    return r == NSAlertFirstButtonReturn;
}

// The code for an iPad that waits for it, although this computer has already agreed: a window that goes away
// by itself once the iPad has answered. Sessions keep running behind it. By number: several iPads may wait at once.
static NSMutableDictionary<NSNumber *, NSAlert *> *gCodes;

void ipd_mac_hide_code(uint32_t window) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [gCodes[@(window)].window orderOut:nil];
        [gCodes removeObjectForKey:@(window)];
    });
}

void ipd_mac_show_code(uint32_t window, const char *peer, const char *code) {
    NSString *p = [NSString stringWithUTF8String:peer];
    NSString *c = [NSString stringWithUTF8String:code];
    dispatch_async(dispatch_get_main_queue(), ^{
        NSAlert *a = [NSAlert new];
        a.messageText = [NSString stringWithFormat:T(@"Code for “%@”: %@", @"Код для «%@»: %@"), p, c];
        a.informativeText = T(@"Type it in on the device. It asks for the code because it does not know this computer.",
                              @"Введите его на устройстве. Оно спрашивает код, потому что не знает этот компьютер.");
        NSButton *b = [a addButtonWithTitle:T(@"Hide", @"Скрыть")];
        b.target = a.window; // not run modally: the button only puts the window away
        b.action = @selector(orderOut:);
        [a layout];
        a.window.level = NSFloatingWindowLevel;
        [a.window center];
        NSPoint at = a.window.frame.origin; // beside the ones already there
        [a.window setFrameOrigin:NSMakePoint(at.x + 40 * gCodes.count, at.y - 40 * gCodes.count)];
        if (!gCodes) gCodes = [NSMutableDictionary dictionary];
        gCodes[@(window)] = a;
        [NSApp activateIgnoringOtherApps:YES];
        [a.window makeKeyAndOrderFront:nil];
    });
}

// ---------- power: screens sleeping, waking them, the lid (CLI and app mode) ----------
// Workspace notifications arrive on the main thread, which both modes run (NSApp / CFRunLoopRun).
static atomic_int gScreensAsleep, gSystemAsleep;

void ipd_mac_watch_power(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        atomic_store(&gScreensAsleep, CGDisplayIsAsleep(CGMainDisplayID()) ? 1 : 0);
        NSNotificationCenter *nc = NSWorkspace.sharedWorkspace.notificationCenter;
        [nc addObserverForName:NSWorkspaceScreensDidSleepNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
            atomic_store(&gScreensAsleep, 1);
        }];
        [nc addObserverForName:NSWorkspaceScreensDidWakeNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
            atomic_store(&gScreensAsleep, 0);
        }];
        [nc addObserverForName:NSWorkspaceWillSleepNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
            atomic_store(&gSystemAsleep, 1);
        }];
        [nc addObserverForName:NSWorkspaceDidWakeNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
            atomic_store(&gSystemAsleep, 0);
        }];
    });
}

int ipd_mac_screens_asleep(void) {
    return atomic_load(&gScreensAsleep) || atomic_load(&gSystemAsleep);
}

// Declaring user activity wakes sleeping screens, as a key press would (the lock screen may follow).
void ipd_mac_wake_screens(void) {
    IOPMAssertionID a;
    if (IOPMAssertionDeclareUserActivity(CFSTR("ShowMyScreen: touch on the iPad"), kIOPMUserActiveLocal, &a) == kIOReturnSuccess)
        IOPMAssertionRelease(a);
}

int ipd_mac_lid_closed(void) {
    io_service_t root = IOServiceGetMatchingService(MACH_PORT_NULL, IOServiceMatching("IOPMrootDomain"));
    if (!root) return 0;
    CFTypeRef v = IORegistryEntryCreateCFProperty(root, CFSTR("AppleClamshellState"), kCFAllocatorDefault, 0);
    IOObjectRelease(root);
    int closed = v && CFGetTypeID(v) == CFBooleanGetTypeID() && CFBooleanGetValue(v);
    if (v) CFRelease(v);
    return closed;
}

// ---------- a question to a web server (updates.rs) ----------

// GET: the status, and the text in out (cut to its size); 0 and the reason when there is no answer. Not on the main thread.
int ipd_mac_fetch(const char *url, const char *agent, char *out, size_t outLen) {
    @autoreleasepool {
        out[0] = 0;
        NSURLSessionConfiguration *conf = NSURLSessionConfiguration.ephemeralSessionConfiguration; // no cookies, nothing kept
        conf.timeoutIntervalForRequest = conf.timeoutIntervalForResource = 20;
        conf.HTTPAdditionalHeaders = @{@"User-Agent": @(agent), @"Accept-Language": @"en"}; // (by itself it would tell the user's languages)
        NSURLSession *s = [NSURLSession sessionWithConfiguration:conf];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSData *body;
        __block NSInteger status = 0;
        __block NSString *why;
        [[s dataTaskWithURL:[NSURL URLWithString:@(url)] completionHandler:^(NSData *d, NSURLResponse *r, NSError *e) {
            if (e) why = e.localizedDescription;
            else { body = d; status = ((NSHTTPURLResponse *)r).statusCode; }
            dispatch_semaphore_signal(done);
        }] resume];
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER); // (the session gives up by itself)
        [s finishTasksAndInvalidate];
        if (!status) body = [(why ?: @"no answer") dataUsingEncoding:NSUTF8StringEncoding];
        size_t n = MIN(body.length, outLen - 1);
        [body getBytes:out length:n];
        out[n] = 0;
        return (int)status;
    }
}
