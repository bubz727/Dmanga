package parser

import (
	"fmt"
	"net/url"
	"regexp"
	"strconv"
	"strings"

	"dmanga/internal/core"
	"dmanga/internal/fetcher"
	"dmanga/internal/utils"
	"github.com/PuerkitoBio/goquery"
)

var (
	// Regex astro props : "url": [0, "https://..."]
	asuraAstroRegex = regexp.MustCompile(`"url":\s*\[0,\s*"([^"]+)"\]`)
)

type AsuraScans struct{}

func NewAsuraScans() *AsuraScans {
	return &AsuraScans{}
}

func (a *AsuraScans) Name() string {
	return "Asura Scans"
}

func (a *AsuraScans) Domains() []string {
	return []string{
		"asurascans.com",
	}
}

// IsSeriesURL checks whether the URL points to an Asura Scans series/comic page
func (a *AsuraScans) IsSeriesURL(rawURL string) bool {
	parsed, err := url.Parse(rawURL)
	if err != nil {
		return false
	}
	path := strings.ToLower(parsed.Path)
	return (strings.Contains(path, "/comics/") || strings.Contains(path, "/series/")) && !strings.Contains(path, "/chapter/")
}

// GetSeries fetches the series title and all chapter entries from Asura Scans
func (a *AsuraScans) GetSeries(seriesURL string) (*core.Series, error) {
	parsedURL, err := url.Parse(seriesURL)
	if err != nil {
		return nil, err
	}
	host := parsedURL.Host
	if host == "" {
		host = "asurascans.com"
	}

	doc, _, err := fetcher.FetchHTML(seriesURL, map[string]string{
		"Referer": fmt.Sprintf("https://%s/", host),
	})
	if err != nil {
		return nil, err
	}

	// 1. Extract series title from article h1, or h1, or title
	title := strings.TrimSpace(doc.Find("article h1, h1").First().Text())
	if title == "" {
		title = strings.TrimSpace(doc.Find("title").First().Text())
		if idx := strings.Index(title, "|"); idx != -1 {
			title = strings.TrimSpace(title[:idx])
		}
	}

	// 2. Extract chapters
	var chapters []core.ChapterItem
	seen := make(map[string]bool)

	doc.Find("div.divide-y a[href*='/chapter/'], a.group[href*='/chapter/']").Each(func(i int, s *goquery.Selection) {
		chURL, exists := s.Attr("href")
		if !exists || strings.TrimSpace(chURL) == "" {
			return
		}
		chURL = strings.TrimSpace(chURL)
		if !strings.HasPrefix(chURL, "http") {
			chURL = fmt.Sprintf("https://%s%s", host, chURL)
		}
		if seen[chURL] {
			return
		}
		seen[chURL] = true

		titleEl := s.Find("span.font-medium, span").First()
		label := strings.TrimSpace(titleEl.Text())

		// Skip header/navigation quick-jump buttons like "First Chapter", "Last Chapter"
		if strings.EqualFold(label, "First Chapter") || strings.EqualFold(label, "Last Chapter") {
			return
		}

		numStr := utils.ExtractChapterNumber(label)
		numVal := -1.0
		if numStr != "" {
			if v, err := strconv.ParseFloat(numStr, 64); err == nil {
				numVal = v
			}
		}

		chTitle := utils.NormalizeChapterTitle(label)
		if chTitle == "" && numVal >= 0 {
			chTitle = fmt.Sprintf("Ch %v", numVal)
		}

		// Detect locked / Early Access chapter markers based on Asura's actual DOM structure & 6h window
		itemText := s.Text()
		dateText := strings.ToLower(strings.TrimSpace(s.Find("span.text-sm.text-white\\/40, span.text-sm").First().Text()))
		isRecentEarlyAccess := dateText == "just now" ||
			strings.Contains(dateText, "sec") ||
			strings.Contains(dateText, "min") ||
			strings.HasPrefix(dateText, "1 hour") ||
			strings.HasPrefix(dateText, "2 hour") ||
			strings.HasPrefix(dateText, "3 hour") ||
			strings.HasPrefix(dateText, "4 hour") ||
			strings.HasPrefix(dateText, "5 hour")

		isLocked := strings.Contains(itemText, "Early Access") ||
			strings.Contains(itemText, "Unlocks in") ||
			s.Find("path[d*='M5 9V7a5']").Length() > 0 ||
			isRecentEarlyAccess

		chapters = append(chapters, core.ChapterItem{
			Number:   numVal,
			Title:    chTitle,
			URL:      chURL,
			IsLocked: isLocked,
		})
	})

	return &core.Series{
		Title:    title,
		URL:      seriesURL,
		Chapters: chapters,
	}, nil
}

// ExtractAsuraChapterTitle extracts the chapter title from the Asura Scans HTML document
func ExtractAsuraChapterTitle(doc *goquery.Document) string {
	if doc == nil {
		return ""
	}
	rawTitle := strings.TrimSpace(strings.Join(strings.Fields(doc.Find("div.font-semibold.truncate").First().Text()), " "))
	return utils.NormalizeChapterTitle(rawTitle)
}

// GetChapter implements core.ChapterParser to extract both chapter title and image URLs
func (a *AsuraScans) GetChapter(chapterURL string) (*core.Chapter, error) {
	parsedURL, err := url.Parse(chapterURL)
	if err != nil {
		return nil, err
	}
	baseHost := parsedURL.Host

	doc, _, err := fetcher.FetchHTML(chapterURL, map[string]string{
		"Referer": fmt.Sprintf("https://%s/", baseHost),
	})
	if err != nil {
		return nil, err
	}

	chapterTitle := ExtractAsuraChapterTitle(doc)

	// Extract page URLs directly from the Astro Island ChapterReader component
	island := doc.Find("astro-island[component-url*='ChapterReader']").First()
	if props, exists := island.Attr("props"); exists && props != "" {
		cleanProps := strings.ReplaceAll(props, "&quot;", "\"")

		// Check if chapter is locked or premium (e.g. "isLocked":[0,true] or "isPremium":[0,true])
		if strings.Contains(cleanProps, `"isLocked":[0,true]`) ||
			strings.Contains(cleanProps, `"isPremium":[0,true]`) ||
			strings.Contains(doc.Find("title").Text(), "Premium") {
			return nil, fmt.Errorf("chapter is locked / premium (Early Access)")
		}

		matches := asuraAstroRegex.FindAllStringSubmatch(cleanProps, -1)
		if len(matches) > 0 {
			var astroUrls []string
			seen := make(map[string]bool)
			for _, m := range matches {
				if len(m) > 1 {
					cleanURL := utils.CleanImageURL(m[1], baseHost)
					if cleanURL != "" && !seen[cleanURL] {
						seen[cleanURL] = true
						astroUrls = append(astroUrls, cleanURL)
					}
				}
			}
			if len(astroUrls) > 0 {
				return &core.Chapter{
					Title:  chapterTitle,
					Images: astroUrls,
				}, nil
			}
		}
	}

	return nil, core.ErrNoImagesFound
}

// GetImages implements core.Parser for backward compatibility
func (a *AsuraScans) GetImages(chapterURL string) ([]string, error) {
	chap, err := a.GetChapter(chapterURL)
	if err != nil {
		return nil, err
	}
	return chap.Images, nil
}

func init() {
	Register(NewAsuraScans())
}
