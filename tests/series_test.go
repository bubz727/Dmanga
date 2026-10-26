package tests

import (
	"strings"
	"testing"

	"dmanga/internal/core"
	"dmanga/internal/parser"
	"dmanga/internal/utils"
	"github.com/PuerkitoBio/goquery"
)

func TestWeebCentralIsSeriesURL(t *testing.T) {
	wc := parser.NewWeebCentral()

	seriesURLs := []string{
		"https://weebcentral.com/series/01J76XY78V6E69D8C61TNGF4E8/Star-Embracing-Swordmaster",
		"https://weebcentral.com/series/01J76XY78V6E69D8C61TNGF4E8",
	}

	for _, u := range seriesURLs {
		if !wc.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be true for %s", u)
		}
	}

	chapterURLs := []string{
		"https://weebcentral.com/chapters/01M5DR493EHYY89H1S8B8GY0EG",
		"https://weebcentral.com/chapters/01M5DR493EHYY89H1S8B8GY0EG/images",
	}

	for _, u := range chapterURLs {
		if wc.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be false for chapter URL %s", u)
		}
	}
}

func TestSeriesFilterWorkflow(t *testing.T) {
	series := &core.Series{
		Title: "Solo Leveling",
		URL:   "https://weebcentral.com/series/example",
		Chapters: []core.ChapterItem{
			{Number: 1, Title: "Chapter 1", URL: "https://weebcentral.com/chapters/1", IsLocked: false},
			{Number: 2, Title: "Chapter 2", URL: "https://weebcentral.com/chapters/2", IsLocked: false},
			{Number: 3, Title: "Chapter 3", URL: "https://weebcentral.com/chapters/3", IsLocked: true}, // Locked!
			{Number: 4, Title: "Chapter 4", URL: "https://weebcentral.com/chapters/4", IsLocked: false},
			{Number: 5, Title: "Chapter 5", URL: "https://weebcentral.com/chapters/5", IsLocked: true}, // Locked!
			{Number: 6, Title: "Chapter 6", URL: "https://weebcentral.com/chapters/6", IsLocked: false},
		},
	}

	// 1. By default, locked chapters (Ch 3, Ch 5) are excluded
	freeChaps := core.FilterChapters(series.Chapters, core.FilterOptions{})
	if len(freeChaps) != 4 {
		t.Fatalf("expected 4 free chapters, got %d", len(freeChaps))
	}
	for _, ch := range freeChaps {
		if ch.IsLocked {
			t.Errorf("locked chapter %s found in default filter", ch.Title)
		}
	}

	// 2. Filter with range 2-5 (free: 2, 4)
	rangeChaps := core.FilterChapters(series.Chapters, core.FilterOptions{Range: "2-5"})
	if len(rangeChaps) != 2 {
		t.Fatalf("expected 2 free chapters in range 2-5, got %d", len(rangeChaps))
	}
	if rangeChaps[0].Number != 2 || rangeChaps[1].Number != 4 {
		t.Errorf("unexpected range chapters: %+v", rangeChaps)
	}

	// 3. Filter with latest 2 (free: 4, 6)
	latestChaps := core.FilterChapters(series.Chapters, core.FilterOptions{Latest: 2})
	if len(latestChaps) != 2 {
		t.Fatalf("expected 2 latest chapters, got %d", len(latestChaps))
	}
	if latestChaps[0].Number != 4 || latestChaps[1].Number != 6 {
		t.Errorf("unexpected latest chapters: %+v", latestChaps)
	}

	// 4. Include locked with range
	lockedIncluded := core.FilterChapters(series.Chapters, core.FilterOptions{Range: "2-5", IncludeLocked: true})
	if len(lockedIncluded) != 4 {
		t.Fatalf("expected 4 chapters (including locked), got %d", len(lockedIncluded))
	}
}

func TestAsuraIsSeriesURL(t *testing.T) {
	asura := parser.NewAsuraScans()

	seriesURLs := []string{
		"https://asurascans.com/comics/star-embracing-swordmaster-11fe7da3",
		"https://asurascans.com/series/star-embracing-swordmaster",
	}

	for _, u := range seriesURLs {
		if !asura.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be true for %s", u)
		}
	}

	chapterURLs := []string{
		"https://asurascans.com/comics/star-embracing-swordmaster-11fe7da3/chapter/145",
		"https://asurascans.com/series/solo-max-level-newbie/chapter/1",
	}

	for _, u := range chapterURLs {
		if asura.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be false for chapter URL %s", u)
		}
	}
}

func TestAsuraLockedChapterFromActualHTML(t *testing.T) {
	// Exact HTML snippet from Asura Scans locked chapter (locked.txt)
	html := `<a href="/comics/noble-lady-reformation-guide-11fe7da3/chapter/48" data-astro-prefetch="hover" class="group flex items-center justify-between px-4 py-4 transition-colors bg-gradient-to-r from-amber-500/5 to-transparent hover:from-amber-500/10"><div class="flex items-center gap-3 min-w-0 flex-1"><div class="flex-shrink-0 w-8 h-8 rounded-md bg-gradient-to-br from-amber-500/20 to-orange-600/20 flex items-center justify-center ring-1 ring-amber-500/30"><svg class="w-4 h-4 text-amber-400" fill="currentColor" viewBox="0 0 20 20"><path fill-rule="evenodd" d="M5 9V7a5 5 0 0110 0v2a2 2 0 012 2v5a2 2 0 01-2 2H5a2 2 0 01-2-2v-5a2 2 0 012-2zm8-2v2H7V7a3 3 0 016 0z" clip-rule="evenodd"></path></svg></div><div class="min-w-0 flex-1"><div class="flex items-center gap-2"><span class="font-medium transition-colors text-amber-100/90">Chapter <!-- -->48</span><span class="flex-shrink-0 inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-gradient-to-r from-amber-500/20 to-orange-500/20 text-[10px] font-bold text-amber-300 uppercase tracking-wider ring-1 ring-amber-500/30"><svg class="w-2.5 h-2.5" fill="currentColor" viewBox="0 0 20 20"><path fill-rule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zm1-12a1 1 0 10-2 0v4a1 1 0 00.293.707l2.828 2.829a1 1 0 101.415-1.415L11 9.586V6z" clip-rule="evenodd"></path></svg>Early Access</span></div><span class="block text-amber-400/80 text-sm mt-0.5">Unlocks in 4h 24m</span></div></div><div class="flex-shrink-0 ml-3 text-right"><span class="text-sm text-amber-400/60">1 hour ago</span></div></a>`

	doc, err := goquery.NewDocumentFromReader(strings.NewReader(html))
	if err != nil {
		t.Fatalf("failed to parse HTML: %v", err)
	}

	s := doc.Find("a").First()
	itemText := s.Text()
	isLocked := strings.Contains(itemText, "Early Access") ||
		strings.Contains(itemText, "Unlocks in") ||
		s.Find("path[d*='M5 9V7a5']").Length() > 0

	if !isLocked {
		t.Errorf("expected isLocked to be true for actual Asura locked HTML")
	}

	titleEl := s.Find("span.font-medium").First()
	label := strings.TrimSpace(titleEl.Text())
	numStr := utils.ExtractChapterNumber(label)
	if numStr != "48" {
		t.Errorf("expected chapter number 48, got %q", numStr)
	}
}

func TestAsuraRecentDateEarlyAccessDetection(t *testing.T) {
	// Recent chapter with "Just now" (like Chapter 108)
	htmlJustNow := `<a href="/comics/test/chapter/108" class="group"><div class="flex items-center gap-2"><span class="font-medium">Chapter 108</span></div><span class="text-sm text-white/40">Just now</span></a>`
	doc, err := goquery.NewDocumentFromReader(strings.NewReader(htmlJustNow))
	if err != nil {
		t.Fatalf("failed to parse: %v", err)
	}

	s := doc.Find("a").First()
	dateText := strings.ToLower(strings.TrimSpace(s.Find("span.text-sm.text-white\\/40, span.text-sm").First().Text()))
	isRecent := dateText == "just now" || strings.Contains(dateText, "sec") || strings.Contains(dateText, "min") || strings.HasPrefix(dateText, "1 hour")
	if !isRecent {
		t.Errorf("expected isRecent to be true for 'Just now'")
	}
}




