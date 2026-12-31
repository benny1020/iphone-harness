#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#include <stdlib.h>
#include <string.h>

char *harness_recognize_text(const unsigned char *image, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)image length:length freeWhenDone:NO];
        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithData:data options:@{}];
        VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        if (@available(macOS 13.0, *)) {
            request.automaticallyDetectsLanguage = YES;
        }
        if (![handler performRequests:@[request] error:NULL]) {
            return NULL;
        }
        NSMutableArray *result = [NSMutableArray array];
        for (VNRecognizedTextObservation *observation in request.results) {
            VNRecognizedText *match = [observation topCandidates:1].firstObject;
            if (!match.string.length) {
                continue;
            }
            CGRect box = observation.boundingBox;
            [result addObject:@{
                @"text": match.string,
                @"confidence": @(match.confidence),
                @"x": @(CGRectGetMidX(box)),
                @"y": @(1 - CGRectGetMidY(box)),
                @"width": @(CGRectGetWidth(box)),
                @"height": @(CGRectGetHeight(box))
            }];
        }
        NSData *json = [NSJSONSerialization dataWithJSONObject:result options:0 error:NULL];
        if (json == nil) {
            return NULL;
        }
        char *buffer = malloc(json.length + 1);
        if (buffer != NULL) {
            memcpy(buffer, json.bytes, json.length);
            buffer[json.length] = '\0';
        }
        return buffer;
    }
}

void harness_free_text(char *buffer) {
    free(buffer);
}
