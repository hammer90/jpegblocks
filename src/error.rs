use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    NotAJpeg,
    UnexpectedEndOfHeader,
    ExpectedMarker {
        offset: usize,
    },
    MalformedSegment {
        marker: u8,
    },
    UnexpectedMarker {
        marker: u8,
    },
    UnsupportedProcess {
        marker: u8,
    },
    UnsupportedPrecision {
        bits: u8,
    },
    UnsupportedComponentCount {
        count: u8,
    },
    /// `component` is the index within the frame: 0 = Y, 1 = Cb, 2 = Cr.
    UnsupportedSampling {
        component: u8,
        horizontal: u8,
        vertical: u8,
    },
    UnsupportedDimensions {
        width: u16,
        height: u16,
    },
    UnsupportedRestartInterval,
    UnsupportedScan,
    MissingFrameHeader,
    MissingQuantizationTable {
        id: u8,
    },
    MissingHuffmanTable {
        class: HuffmanClass,
        id: u8,
    },
    InvalidHuffmanTable,
    InvalidHuffmanCode,
    InvalidCoefficient,
    UnexpectedEndOfScan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HuffmanClass {
    Dc,
    Ac,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAJpeg => write!(f, "data does not start with a JPEG SOI marker"),
            Error::UnexpectedEndOfHeader => write!(f, "JPEG data ends before the first scan"),
            Error::ExpectedMarker { offset } => {
                write!(f, "expected a marker at byte offset {offset}")
            }
            Error::MalformedSegment { marker } => {
                write!(f, "malformed marker segment 0xFF{marker:02X}")
            }
            Error::UnexpectedMarker { marker } => {
                write!(f, "unexpected marker 0xFF{marker:02X} before the scan")
            }
            Error::UnsupportedProcess { marker } => write!(
                f,
                "unsupported JPEG coding process (SOF marker 0xFF{marker:02X}), only baseline (0xFFC0) is supported"
            ),
            Error::UnsupportedPrecision { bits } => {
                write!(
                    f,
                    "unsupported sample precision of {bits} bits, only 8 bits are supported"
                )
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
                "unsupported sampling factors {horizontal}x{vertical} for component {component}, only 4:2:2 (Y 2x1, Cb 1x1, Cr 1x1) is supported"
            ),
            Error::UnsupportedDimensions { width, height } => write!(
                f,
                "unsupported image size {width}x{height}, width and height must be non-zero multiples of 8"
            ),
            Error::UnsupportedRestartInterval => write!(f, "restart intervals are not supported"),
            Error::UnsupportedScan => write!(
                f,
                "unsupported scan, only a single interleaved scan over Y, Cb and Cr is supported"
            ),
            Error::MissingFrameHeader => write!(f, "scan starts before the frame header"),
            Error::MissingQuantizationTable { id } => {
                write!(f, "quantization table {id} is referenced but not defined")
            }
            Error::MissingHuffmanTable { class, id } => {
                write!(
                    f,
                    "{class:?} Huffman table {id} is referenced but not defined"
                )
            }
            Error::InvalidHuffmanTable => write!(f, "invalid Huffman table definition"),
            Error::InvalidHuffmanCode => write!(f, "invalid Huffman code in the scan data"),
            Error::InvalidCoefficient => write!(f, "invalid DCT coefficient in the scan data"),
            Error::UnexpectedEndOfScan => {
                write!(f, "scan data ends before all blocks were decoded")
            }
        }
    }
}

impl core::error::Error for Error {}
