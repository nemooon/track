// A 2x virtual display made the main one, kept until killed: vdisplay <points wide> <points high>
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(NSUInteger)w height:(NSUInteger)h refreshRate:(double)r;
@end
@interface CGVirtualDisplaySettings : NSObject
@property(retain) NSArray *modes;
@property unsigned int hiDPI;
@end
@interface CGVirtualDisplayDescriptor : NSObject
@property(retain) dispatch_queue_t queue;
@property(retain) NSString *name;
@property unsigned int maxPixelsWide, maxPixelsHigh, serialNum, productID, vendorID;
@property CGSize sizeInMillimeters;
@end
@interface CGVirtualDisplay : NSObject
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)d;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)s;
@property(readonly) unsigned int displayID;
@end
static void list(void) {
  CGDirectDisplayID ids[8]; uint32_t n = 0;
  CGGetOnlineDisplayList(8, ids, &n);
  for (uint32_t i = 0; i < n; i++) {
    CGRect b = CGDisplayBounds(ids[i]);
    CGDisplayModeRef m = CGDisplayCopyDisplayMode(ids[i]);
    printf("display %u main=%d bounds=%g,%g %gx%g pixels=%zux%zu\n", ids[i], CGDisplayIsMain(ids[i]), b.origin.x, b.origin.y, b.size.width, b.size.height, CGDisplayModeGetPixelWidth(m), CGDisplayModeGetPixelHeight(m));
  }
  fflush(stdout);
}
int main(int c, char **v) { @autoreleasepool {
  size_t w = atoi(v[1]), h = atoi(v[2]);
  list();
  CGDirectDisplayID old = CGMainDisplayID();
  CGVirtualDisplayDescriptor *d = [CGVirtualDisplayDescriptor new];
  d.queue = dispatch_get_main_queue(); d.name = @"Shots";
  d.maxPixelsWide = w * 2; d.maxPixelsHigh = h * 2;
  d.sizeInMillimeters = CGSizeMake(w * 2 * 25.4 / 220, h * 2 * 25.4 / 220);
  d.serialNum = 1; d.productID = 0x1234; d.vendorID = 0x3456;
  static CGVirtualDisplay *vd;
  vd = [[CGVirtualDisplay alloc] initWithDescriptor:d];
  CGVirtualDisplaySettings *s = [CGVirtualDisplaySettings new];
  s.hiDPI = 1;
  s.modes = @[[[CGVirtualDisplayMode alloc] initWithWidth:w * 2 height:h * 2 refreshRate:60], [[CGVirtualDisplayMode alloc] initWithWidth:w height:h refreshRate:60]];
  printf("apply=%d id=%u\n", [vd applySettings:s], vd.displayID); fflush(stdout);
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
    CFDictionaryRef o = (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGDisplayShowDuplicateLowResolutionModes: @YES};
    NSArray *modes = CFBridgingRelease(CGDisplayCopyAllDisplayModes(vd.displayID, o));
    CGDisplayModeRef pick = NULL;
    for (id x in modes) {
      CGDisplayModeRef m = (__bridge CGDisplayModeRef)x;
      printf("mode %zux%zu pixels %zux%zu\n", CGDisplayModeGetWidth(m), CGDisplayModeGetHeight(m), CGDisplayModeGetPixelWidth(m), CGDisplayModeGetPixelHeight(m));
      if (CGDisplayModeGetWidth(m) == w && CGDisplayModeGetPixelWidth(m) == w * 2) pick = m;
    }
    CGDisplayConfigRef cfg;
    CGBeginDisplayConfiguration(&cfg);
    if (pick) CGConfigureDisplayWithDisplayMode(cfg, vd.displayID, pick, NULL);
    CGConfigureDisplayMirrorOfDisplay(cfg, vd.displayID, kCGNullDirectDisplay);
    CGConfigureDisplayOrigin(cfg, vd.displayID, 0, 0);
    if (old != vd.displayID) CGConfigureDisplayOrigin(cfg, old, (int32_t)w, 0);
    printf("configure=%d picked=%d\n", CGCompleteDisplayConfiguration(cfg, kCGConfigureForSession), pick != NULL);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ list(); printf("ready\n"); fflush(stdout); });
  });
  dispatch_main();
} }
