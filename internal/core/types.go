package core

// Chapter represents a manga chapter with its title and image URLs
type Chapter struct {
	Title  string
	Images []string
}

// ChapterItem represents a single chapter entry in a manga's chapter list
type ChapterItem struct {
	Number   float64 // Numeric value for accurate sorting (e.g. 1, 14.5, 143)
	Title    string  // Chapter title/label (e.g. "Ch 143", "Chapter 10")
	URL      string  // Direct link to the chapter
	IsLocked bool    // Indicates whether the chapter is locked/paywalled
}

// Series represents an entire manga series/title with its chapters
type Series struct {
	Title    string        // Main manga series title
	URL      string        // Link to the main series page
	Chapters []ChapterItem // List of all chapters found
}

// Parser is the primary interface implemented by every website parser
type Parser interface {
	Name() string
	Domains() []string
	GetImages(chapterURL string) ([]string, error)
}

// ChapterParser is an optional interface implemented by parsers that extract both chapter title and image URLs
type ChapterParser interface {
	GetChapter(chapterURL string) (*Chapter, error)
}

// SeriesParser is an optional interface implemented by parsers that extract series metadata and chapter lists
type SeriesParser interface {
	// IsSeriesURL checks whether the format of the URL is a series/title page (not a single chapter)
	IsSeriesURL(rawURL string) bool
	// GetSeries fetches the series title and list of chapters
	GetSeries(seriesURL string) (*Series, error)
}

// ImageProcessor allows a parser to process or descramble raw image bytes before saving them to disk
type ImageProcessor interface {
	ProcessImage(rawBytes []byte, imageURL string) ([]byte, error)
}

