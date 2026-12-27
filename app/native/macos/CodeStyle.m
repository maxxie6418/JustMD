#import "CodeStyle.h"
#import "Style.h"

typedef NS_ENUM(NSUInteger, Syntax) { Plain, JavaScript, Rust, Python, JSON, Diff };

static Syntax syntaxFor(NSString *info) {
    static NSDictionary<NSString *, NSNumber *> *languages;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        languages = @{
            @"js":@(JavaScript), @"javascript":@(JavaScript), @"jsx":@(JavaScript),
            @"ts":@(JavaScript), @"typescript":@(JavaScript), @"tsx":@(JavaScript),
            @"rust":@(Rust), @"rs":@(Rust), @"python":@(Python), @"py":@(Python),
            @"json":@(JSON), @"jsonc":@(JSON), @"diff":@(Diff), @"patch":@(Diff)
        };
    });
    NSCharacterSet *whitespace = NSCharacterSet.whitespaceAndNewlineCharacterSet;
    NSString *name = [[info stringByTrimmingCharactersInSet:whitespace] lowercaseString];
    NSRange end = [name rangeOfCharacterFromSet:whitespace];
    if (end.location != NSNotFound) name = [name substringToIndex:end.location];
    return languages[name].unsignedIntegerValue;
}

static NSSet *words(NSString *list) {
    return [NSSet setWithArray:[list componentsSeparatedByString:@" "]];
}

static unichar unit(NSString *code, NSUInteger i) {
    return i < code.length ? [code characterAtIndex:i] : 0;
}

static BOOL digit(unichar c) { return c >= '0' && c <= '9'; }
static BOOL wordChar(unichar c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || digit(c) ||
        c == '_' || c == '$' || c >= 0x80;
}

static NSUInteger afterString(NSString *code, NSUInteger start, Syntax syntax) {
    unichar quote = unit(code,start);
    BOOL triple = syntax == Python && unit(code,start+1) == quote && unit(code,start+2) == quote;
    NSUInteger i = start + (triple ? 3 : 1);
    while (i < code.length) {
        unichar c = unit(code,i++);
        if (c == '\\') {
            if (i < code.length) i++;
        } else if (c == quote) {
            if (!triple) return i;
            if (unit(code,i) == quote && unit(code,i+1) == quote) return i+2;
        } else if (c == '\n' && !triple && quote != '`' && syntax != Rust) break;
    }
    return i;
}

static NSUInteger afterNumber(NSString *code, NSUInteger i) {
    unichar prefix = unit(code,i+1);
    if (unit(code,i) == '0' && (prefix == 'x' || prefix == 'b' || prefix == 'o' ||
            prefix == 'X' || prefix == 'B' || prefix == 'O')) {
        i += 2;
        while (wordChar(unit(code,i))) ++i;
        return i;
    }
    while (digit(unit(code,i)) || unit(code,i) == '_') ++i;
    if (unit(code,i) == '.' && digit(unit(code,i+1))) {
        ++i;
        while (digit(unit(code,i)) || unit(code,i) == '_') ++i;
    }
    if (unit(code,i) == 'e' || unit(code,i) == 'E') {
        NSUInteger j = i+1;
        if (unit(code,j) == '+' || unit(code,j) == '-') ++j;
        if (digit(unit(code,j))) {
            while (digit(unit(code,j))) ++j;
            i = j;
        }
    }
    return i;
}

static NSColor *ink(unsigned rgb) {
    return [NSColor colorWithSRGBRed:(rgb >> 16) / 255.0 green:((rgb >> 8) & 255) / 255.0
                               blue:(rgb & 255) / 255.0 alpha:1];
}

void JMDHighlightCode(NSMutableAttributedString *body, NSRange range, NSString *language, JMDStyle *style) {
    // Bound both work and attributed-string fragmentation. Unknown or very
    // large blocks retain the existing monospaced style and original text.
    if (!range.length || range.length > 65536 || range.location > body.length ||
        range.length > body.length - range.location || !language.length || language.length > 256) return;
    Syntax syntax = syntaxFor(language);
    if (syntax == Plain) return;

    static NSDictionary<NSNumber *, NSSet *> *keywords;
    static NSSet *literals;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        keywords = @{
            @(JavaScript):words(@"abstract as async await break case catch class const continue debugger declare "
                @"default delete do else enum export extends finally for from function if implements import in "
                @"instanceof interface keyof let new of private protected public readonly return static super "
                @"switch this throw try type typeof var void while with yield"),
            @(Rust):words(@"as async await break const continue crate dyn else enum extern fn for if impl in "
                @"let loop match mod move mut pub ref return self Self static struct super trait type unsafe use where while"),
            @(Python):words(@"and as assert async await break class continue def del elif else except finally for "
                @"from global if import in is lambda nonlocal not or pass raise return try while with yield")
        };
        literals = words(@"true false null undefined NaN Infinity True False None Some Ok Err");
    });
    NSSet *reserved = keywords[@(syntax)];
    NSColor *keyword = ink(style.dark ? 0xcba8f5 : 0x804599);
    NSColor *number = ink(style.dark ? 0xf2b77b : 0x984a19);
    NSColor *string = ink(style.dark ? 0x92d2aa : 0x246644);
    NSColor *deleted = ink(style.dark ? 0xf99b99 : 0xaa3535);
    NSString *code = [body.string substringWithRange:range];
    NSUInteger i = 0, runs = 0;
    [body beginEditing];
    while (i < code.length && runs < 4096) {
        NSUInteger start = i;
        unichar c = unit(code,i++), next = unit(code,i);
        NSColor *color = nil;
        if (syntax == Diff) {
            i = NSMaxRange([code lineRangeForRange:NSMakeRange(start,0)]);
            if (c == '@' || (c == '+' && next == '+' && unit(code,start+2) == '+') ||
                (c == '-' && next == '-' && unit(code,start+2) == '-')) color = style.accent;
            else if (c == '+') color = string;
            else if (c == '-') color = deleted;
        } else if ((syntax == Python && c == '#') || (syntax != Python && c == '/' && next == '/')) {
            while (i < code.length && unit(code,i) != '\n') ++i;
            color = style.secondary;
        } else if (syntax != Python && c == '/' && next == '*') {
            ++i;
            while (i < code.length && !(unit(code,i) == '*' && unit(code,i+1) == '/')) ++i;
            i = MIN(code.length, i+2);
            color = style.secondary;
        } else if (syntax == Rust && c == '\'' && wordChar(next) && unit(code,i+1) != '\'' &&
                   !(CFStringIsSurrogateHighCharacter(next) && unit(code,i+2) == '\'')) {
            // A Rust lifetime such as 'a is not a quoted character.
            while (wordChar(unit(code,i))) ++i;
            color = keyword;
        } else if (c == '"' || c == '\'' || (syntax == JavaScript && c == '`')) {
            i = afterString(code,start,syntax);
            NSUInteger j = i;
            while (unit(code,j) == ' ' || unit(code,j) == '\t') ++j;
            color = syntax == JSON && unit(code,j) == ':' ? style.accent : string;
        } else if (digit(c)) {
            i = afterNumber(code,start);
            color = number;
        } else if (wordChar(c)) {
            while (wordChar(unit(code,i))) ++i;
            NSString *word = [code substringWithRange:NSMakeRange(start,i-start)];
            if ([reserved containsObject:word]) color = keyword;
            else if ([literals containsObject:word]) color = number;
            else if (unit(code,i) == '(' || (syntax == Rust && unit(code,i) == '!')) color = style.accent;
        }
        if (color) {
            [body addAttribute:NSForegroundColorAttributeName value:color range:NSMakeRange(range.location+start, i-start)];
            ++runs;
        }
    }
    [body endEditing];
}
