package parser

import (
	"fmt"
	"net/url"
	"strconv"
	"strings"

	"dmanga/internal/core"
	"dmanga/internal/fetcher"
	"dmanga/internal/utils"
	"github.com/PuerkitoBio/goquery"
)

type WeebCentral struct{}

func NewWeebCentral() *WeebCentral {
	return &WeebCentral{}
}

func (w *WeebCentral) Name() string {
	return "Weeb Central"
}

func (w *WeebCentral) Domains() []string {
	return []string{
		"weebcentral.com",
	}
}

// IsSeriesURL checks whether the URL points to a WeebCentral series page
func (w *WeebCentral) IsSeriesURL(rawURL string) bool {
	parsed, err := url.Parse(rawURL)
	if err != nil {
		return false
	}
	return strings.Contains(parsed.Path, "/series/") && !strings.Contains(parsed.Path, "/chapters/")
}

// GetSeries fetches the series title and all chapter entries from WeebCentral
func (w *WeebCentral) GetSeries(seriesURL string) (*core.Series, error) {
	parsedURL, err := url.Parse(seriesURL)
	if err != nil {
		return nil, err
	}
	host := parsedURL.Host

	// Clean path to extract series ID
	cleanPath := strings.Trim(parsedURL.Path, "/")
	parts := strings.Split(cleanPath, "/")

	seriesID := ""
	for i, part := range parts {
		if part == "series" && i+1 < len(parts) {
			seriesID = parts[i+1]
			break
		}
	}
	if seriesID == "" {
		return nil, fmt.Errorf("could not extract series ID from URL: %s", seriesURL)
	}

	// 1. Fetch main series page to get Title
	doc, _, err := fetcher.FetchHTML(seriesURL, map[string]string{
		"Referer": fmt.Sprintf("https://%s/", host),
	})
	if err != nil {
		return nil, err
	}

	title := strings.TrimSpace(doc.Find("h1").First().Text())
	if title == "" {
		title = strings.TrimSpace(doc.Find("title").First().Text())
		if idx := strings.Index(title, "|"); idx != -1 {
			title = strings.TrimSpace(title[:idx])
		}
	}

	// 2. Fetch full chapter list endpoint
	fullListURL := fmt.Sprintf("https://%s/series/%s/full-chapter-list", host, seriesID)
	listDoc, _, err := fetcher.FetchHTML(fullListURL, map[string]string{
		"Referer": seriesURL,
	})
	if err != nil {
		return nil, err
	}

	var chapters []core.ChapterItem
	seen := make(map[string]bool)

	listDoc.Find("a[href*='/chapters/']").Each(func(i int, s *goquery.Selection) {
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

		rawTitle := strings.TrimSpace(s.Find("span").First().Text())
		if rawTitle == "" {
			rawTitle = strings.TrimSpace(s.Text())
		}
		numStr := utils.ExtractChapterNumber(rawTitle)
		numVal := -1.0
		if numStr != "" {
			if v, err := strconv.ParseFloat(numStr, 64); err == nil {
				numVal = v
			}
		}

		chTitle := utils.NormalizeChapterTitle(rawTitle)
		if chTitle == "" && numVal >= 0 {
			chTitle = fmt.Sprintf("Ch %v", numVal)
		}

		// Detect locked chapters if any paywall or lock markers present
		isLocked := s.Find(".locked, .fa-lock, svg[data-icon='lock']").Length() > 0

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


func (w *WeebCentral) GetImages(chapterURL string) ([]string, error) {
	parsedURL, err := url.Parse(chapterURL)
	if err != nil {
		return nil, err
	}

	// https://weebcentral.com/chapters/{chapterId}/images?is_prev=False&reading_style=long_strip
	var imagesURL string
	if strings.Contains(chapterURL, "/images") {
		imagesURL = chapterURL
	} else {
		// Clean path to extract chapter ID
		cleanPath := strings.Trim(parsedURL.Path, "/")
		parts := strings.Split(cleanPath, "/")

		// URL format: /chapters/{id} or /chapters/{id}/...
		chapterID := ""
		for i, part := range parts {
			if part == "chapters" && i+1 < len(parts) {
				chapterID = parts[i+1]
				break
			}
		}

		if chapterID != "" {
			imagesURL = fmt.Sprintf("https://%s/chapters/%s/images?is_prev=False&reading_style=long_strip", parsedURL.Host, chapterID)
		} else {
			imagesURL = chapterURL
		}
	}

	doc, _, err := fetcher.FetchHTML(imagesURL, map[string]string{
		"Referer": fmt.Sprintf("https://%s/", parsedURL.Host),
	})
	if err != nil {
		return nil, err
	}

	var images []string
	seen := make(map[string]bool)

	doc.Find("section[x-data~=scroll] > img, section > img").Each(func(i int, s *goquery.Selection) {
		imgURL, exists := s.Attr("src")
		if !exists || strings.TrimSpace(imgURL) == "" {
			imgURL, _ = s.Attr("data-src")
		}

		imgURL = utils.CleanImageURL(imgURL, parsedURL.Host)
		if imgURL != "" && !seen[imgURL] {
			seen[imgURL] = true
			images = append(images, imgURL)
		}
	})

	return core.EnsureImages(images)
}

// GetChapter extracts both the chapter title and image URLs
func (w *WeebCentral) GetChapter(chapterURL string) (*core.Chapter, error) {
	images, err := w.GetImages(chapterURL)
	if err != nil {
		return nil, err
	}

	chapterTitle := ""
	// Fetch reader page (without /images) to get the chapter button text
	readerURL := chapterURL
	if idx := strings.Index(readerURL, "/images"); idx != -1 {
		readerURL = readerURL[:idx]
	}

	parsedURL, _ := url.Parse(readerURL)
	host := ""
	if parsedURL != nil {
		host = parsedURL.Host
	}

	doc, _, err := fetcher.FetchHTML(readerURL, map[string]string{
		"Referer": fmt.Sprintf("https://%s/", host),
	})
	if err == nil && doc != nil {
		text := strings.TrimSpace(doc.Find("button[onclick*='chapter_select_modal'] span, button.btn-secondary span, h1").First().Text())
		if num := utils.ExtractChapterNumber(text); num != "" {
			chapterTitle = fmt.Sprintf("Ch %s", num)
		}
	}

	return &core.Chapter{
		Title:  chapterTitle,
		Images: images,
	}, nil
}

func init() {
	Register(NewWeebCentral())
}
