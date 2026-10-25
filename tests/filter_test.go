package tests

import (
	"testing"

	"dmanga/internal/core"
)

func TestSortChapters(t *testing.T) {
	input := []core.ChapterItem{
		{Number: 10, Title: "Ch 10"},
		{Number: 1, Title: "Ch 1"},
		{Number: 2.5, Title: "Ch 2.5"},
		{Number: 2, Title: "Ch 2"},
	}

	core.SortChapters(input, false)
	expectedAsc := []float64{1, 2, 2.5, 10}
	for i, ch := range input {
		if ch.Number != expectedAsc[i] {
			t.Errorf("SortChapters(asc)[%d] = %v, expected %v", i, ch.Number, expectedAsc[i])
		}
	}

	core.SortChapters(input, true)
	expectedDesc := []float64{10, 2.5, 2, 1}
	for i, ch := range input {
		if ch.Number != expectedDesc[i] {
			t.Errorf("SortChapters(desc)[%d] = %v, expected %v", i, ch.Number, expectedDesc[i])
		}
	}
}

func TestParseRange(t *testing.T) {
	tests := []struct {
		rangeStr string
		input    float64
		expected bool
	}{
		{"1-20", 1, true},
		{"1-20", 14.5, true},
		{"1-20", 20, true},
		{"1-20", 0.5, false},
		{"1-20", 21, false},
		{"50+", 50, true},
		{"50+", 100, true},
		{"50+", 49.9, false},
		{"-10", 0, true},
		{"-10", 5.5, true},
		{"-10", 10, true},
		{"-10", 10.1, false},
		{"5", 5, true},
		{"5", 5.0, true},
		{"5", 6, false},
		{"1-3, 10, 20+", 2, true},
		{"1-3, 10, 20+", 10, true},
		{"1-3, 10, 20+", 25, true},
		{"1-3, 10, 20+", 5, false},
		{"1-20", -1, false}, // non-numeric/negative must not match
	}

	for _, tt := range tests {
		matcher, err := core.ParseRange(tt.rangeStr)
		if err != nil {
			t.Fatalf("ParseRange(%q) returned unexpected error: %v", tt.rangeStr, err)
		}
		res := matcher(tt.input)
		if res != tt.expected {
			t.Errorf("matcher(%q)(%v) = %v, expected %v", tt.rangeStr, tt.input, res, tt.expected)
		}
	}

	// Test invalid range
	_, err := core.ParseRange("invalid,range")
	if err == nil {
		t.Error("expected error for invalid range, got nil")
	}
}

func TestFilterChapters(t *testing.T) {
	sampleChapters := []core.ChapterItem{
		{Number: 1, Title: "Ch 1", IsLocked: false},
		{Number: 2, Title: "Ch 2", IsLocked: false},
		{Number: 3, Title: "Ch 3", IsLocked: true}, // locked!
		{Number: 4, Title: "Ch 4", IsLocked: false},
		{Number: 5, Title: "Ch 5", IsLocked: true}, // locked!
		{Number: 6, Title: "Ch 6", IsLocked: false},
		{Number: 7, Title: "Ch 7", IsLocked: false},
	}

	// 1. Default: Locked chapters are skipped
	res1 := core.FilterChapters(sampleChapters, core.FilterOptions{})
	if len(res1) != 5 {
		t.Fatalf("expected 5 free chapters, got %d", len(res1))
	}
	for _, ch := range res1 {
		if ch.IsLocked {
			t.Errorf("found locked chapter in default result: %s", ch.Title)
		}
	}

	// 2. Include locked
	res2 := core.FilterChapters(sampleChapters, core.FilterOptions{IncludeLocked: true})
	if len(res2) != 7 {
		t.Fatalf("expected 7 chapters with IncludeLocked, got %d", len(res2))
	}

	// 3. Range filter (free chapters are 1, 2, 4, 6, 7)
	res3 := core.FilterChapters(sampleChapters, core.FilterOptions{Range: "2-6"})
	// Within 2-6: free chapters are 2, 4, 6
	if len(res3) != 3 {
		t.Fatalf("expected 3 chapters in range 2-6, got %d", len(res3))
	}
	if res3[0].Number != 2 || res3[1].Number != 4 || res3[2].Number != 6 {
		t.Errorf("unexpected range chapters: %+v", res3)
	}

	// 4. Latest filter
	res4 := core.FilterChapters(sampleChapters, core.FilterOptions{Latest: 2})
	// Free chapters: 1, 2, 4, 6, 7 -> latest 2 are 6 and 7
	if len(res4) != 2 {
		t.Fatalf("expected 2 latest chapters, got %d", len(res4))
	}
	if res4[0].Number != 6 || res4[1].Number != 7 {
		t.Errorf("unexpected latest chapters: %+v", res4)
	}

	// 5. Reverse filter
	res5 := core.FilterChapters(sampleChapters, core.FilterOptions{Range: "1-2", Reverse: true})
	if len(res5) != 2 {
		t.Fatalf("expected 2 chapters, got %d", len(res5))
	}
	if res5[0].Number != 2 || res5[1].Number != 1 {
		t.Errorf("expected reverse order [2, 1], got [%v, %v]", res5[0].Number, res5[1].Number)
	}
}
