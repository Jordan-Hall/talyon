import DeskKit
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// Pictures made small enough for the journal: a JPEG under its 2 MB limit.
enum PictureSize {
    static func picture(_ data: Data, longest: Int = 2400) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: longest]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    /// Always written again, which also leaves out where a photo was taken.
    static func fit(_ data: Data) -> Data? {
        for (longest, quality) in [(2000, 0.85), (1600, 0.75), (1200, 0.65)] {
            guard let image = picture(data, longest: longest) else { return nil }
            let out = NSMutableData()
            guard let file = CGImageDestinationCreateWithData(out as CFMutableData, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
            CGImageDestinationAddImage(file, image, [kCGImageDestinationLossyCompressionQuality: quality] as [CFString: Any] as CFDictionary)
            guard CGImageDestinationFinalize(file) else { return nil }
            if out.length <= JournalScreenshot.maximumBytes { return out as Data }
        }
        return nil
    }
}
