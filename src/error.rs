use core::fmt;

/// Everything that can go wrong while decoding.
///
/// Only the JPEG flavour produced by the ESP32 camera driver is supported:
/// baseline, 8 bit, YCbCr 4:2:2, no restart intervals, width and height being multiples of 8.
/// Anything else results in one of the `Unsupported*` variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    NotAJpeg,
    UnexpectedEndOfData,
    ExpectedMarker,
    InvalidSegmentLength {
        marker: u8,
    },
    UnsupportedMarker {
        marker: u8,
    },
    UnsupportedFrameType {
        marker: u8,
    },
    UnsupportedPrecision {
        bits: u8,
    },
    UnsupportedQuantizationPrecision,
    UnsupportedComponentCount {
        count: u8,
    },
    UnsupportedSampling {
        component: u8,
        horizontal: u8,
        vertical: u8,
    },
    UnsupportedDimensions {
        width: u16,
        height: u16,
    },
    UnsupportedRestartInterval {
        interval: u16,
    },
    UnsupportedTableId {
        id: u8,
    },
    UnsupportedScan,
    InvalidQuantizationTable,
    InvalidHuffmanTable,
    DuplicateFrameHeader,
    MissingFrameHeader,
    MissingQuantizationTable {
        id: u8,
    },
    MissingHuffmanTable {
        id: u8,
    },
    MissingScan,
    CorruptEntropyData,
    MissingEndOfImage,
    /// Allocating the Huffman lookup tables failed, only possible with `HeapLookup`.
    OutOfMemory,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAJpeg => write!(f, "data does not start with a JPEG start-of-image marker"),
            Error::UnexpectedEndOfData => write!(f, "JPEG data ended unexpectedly"),
            Error::ExpectedMarker => write!(f, "expected a marker between header segments"),
            Error::InvalidSegmentLength { marker } => {
                write!(
                    f,
                    "segment of marker 0xFF{marker:02X} has an invalid length"
                )
            }
            Error::UnsupportedMarker { marker } => {
                write!(f, "unsupported marker 0xFF{marker:02X}")
            }
            Error::UnsupportedFrameType { marker } => write!(
                f,
                "unsupported frame type 0xFF{marker:02X}, only baseline JPEG (0xFFC0) is supported"
            ),
            Error::UnsupportedPrecision { bits } => {
                write!(
                    f,
                    "unsupported sample precision of {bits} bits, only 8 bits are supported"
                )
            }
            Error::UnsupportedQuantizationPrecision => {
                write!(f, "16 bit quantization tables are not supported")
            }
            Error::UnsupportedComponentCount { count } => write!(
                f,
                "unsupported number of color components ({count}), only YCbCr with 3 components is supported"
            ),
            Error::UnsupportedSampling {
                component,
                horizontal,
                vertical,
            } => write!(
                f,
                "unsupported sampling factor {horizontal}x{vertical} of component {component}, \
                 only YCbCr 4:2:2 (Y 2x1, Cb 1x1, Cr 1x1) is supported"
            ),
            Error::UnsupportedDimensions { width, height } => write!(
                f,
                "unsupported image size {width}x{height}, width and height must be non-zero multiples of 8"
            ),
            Error::UnsupportedRestartInterval { interval } => {
                write!(
                    f,
                    "restart intervals are not supported (interval {interval})"
                )
            }
            Error::UnsupportedTableId { id } => {
                write!(
                    f,
                    "unsupported table id {id}, only ids 0 and 1 are supported"
                )
            }
            Error::UnsupportedScan => write!(
                f,
                "unsupported scan, only a single interleaved baseline scan over all components is supported"
            ),
            Error::InvalidQuantizationTable => write!(f, "invalid quantization table"),
            Error::InvalidHuffmanTable => write!(f, "invalid Huffman table"),
            Error::DuplicateFrameHeader => write!(f, "more than one frame header"),
            Error::MissingFrameHeader => write!(f, "scan started before the frame header"),
            Error::MissingQuantizationTable { id } => {
                write!(f, "quantization table {id} is used but not defined")
            }
            Error::MissingHuffmanTable { id } => {
                write!(f, "Huffman table {id} is used but not defined")
            }
            Error::MissingScan => write!(f, "image ended before any scan"),
            Error::CorruptEntropyData => write!(f, "corrupt entropy coded data"),
            Error::MissingEndOfImage => {
                write!(f, "image data is not followed by an end-of-image marker")
            }
            Error::OutOfMemory => write!(f, "out of memory for the Huffman lookup tables"),
        }
    }
}

impl core::error::Error for Error {}
