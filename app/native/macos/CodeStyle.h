#import <Cocoa/Cocoa.h>
@class JMDStyle;

// Tint only the projected code. Never insert characters into mapped ranges.
void JMDHighlightCode(NSMutableAttributedString *body, NSRange range, NSString *language, JMDStyle *style);
