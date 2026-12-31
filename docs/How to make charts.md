# How to make charts

A chart is a `<chart>` tag in a note. Coqui draws it with [Apache ECharts](https://echarts.apache.org), in the colours
of your theme, and draws it again when the window changes size. Its numbers are the note's own: nothing is fetched.

## The pattern

Every chart is made of the same three parts.

1. **The tag** says what kind of chart it is and what is true of the whole of it: `<chart type="bar" title="Notes written">`.
2. **The data** is in tags inside it: a `<series>` for each run of numbers, and, for the kinds that are not drawn on axes, an `<axis>` for each spoke of a radar, a `<slice>` for each part of a pie or gauge, and a `<node>` and `<edge>` for each step of a flow.
3. **Anything else ECharts can do** is its own JSON in an `<option>` tag, laid over what Coqui made of the first two (see *Going further*).

A series has a `name`, which the legend shows, and its numbers between its tags, separated by commas:
`<series name="Visits">120, 200, 150</series>`. Numbers that come in pairs or threes, like the points of a scatter plot,
are written as JSON in its `data` attribute instead.

What the tag takes:

| Attribute               | What it does                                                                                                                                                                   |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `type`                  | the kind of chart: `bar`, `line`, `area`, `scatter`, `radar`, `pie`, `donut`, `heatmap`, `gauge`, `funnel`, `sankey`, `graph`, `treemap`, `sunburst`, `boxplot`, `candlestick` |
| `title`, `subtitle`     | the words above it                                                                                                                                                             |
| `x`                     | the categories along the bottom, separated by commas: `x="Mon,Tue,Wed"`                                                                                                        |
| `y`                     | the categories up the side, for a heatmap                                                                                                                                      |
| `x-label`, `y-label`    | the name of each axis                                                                                                                                                          |
| `y-min`, `y-max`        | where the values axis starts and ends, when not where the numbers put it                                                                                                       |
| `height`                | how tall it is: `260` (pixels), `20rem`; 340 pixels when not given                                                                                                             |
| `legend`                | the names of the series under it; shown on its own when there are two or more                                                                                                  |
| `stacked`, `horizontal` | bars or lines on top of each other; bars lying along the side                                                                                                                  |
| `smooth`, `area`        | curved lines; lines filled under                                                                                                                                               |
| `toolbox`               | a button to save the chart as a picture                                                                                                                                        |
| `renderer`              | `svg` (sharp at any size, the default) or `canvas` (quicker with thousands of points)                                                                                          |

A switch like `smooth` is on when it is written, alone or as `smooth="true"`, and off as `smooth="false"`. A
`<series>` takes its own `type`, `color`, `stack`, `smooth` and `area`, so one chart can hold bars and a line.

## 1. Bar

```coqui
<chart type="bar" title="Notes written" x="Mon,Tue,Wed,Thu,Fri,Sat,Sun" y-label="notes">
<series name="This week">5, 8, 3, 9, 6, 2, 1</series>
<series name="Last week">4, 6, 6, 7, 5, 3, 0</series>
</chart>
```

5, 8, 3, 9, 6, 2, 1

4, 6, 6, 7, 5, 3, 0

Add `stacked` to put one week on the other, and `horizontal` to lay the bars along the side.

## 2. Line

```coqui
<chart type="line" title="Words a month" x="Jan,Feb,Mar,Apr,May,Jun" smooth>
<series name="Drafts" area>4200, 5320, 6010, 7340, 6900, 8200</series>
<series name="Edits">2000, 2600, 3100, 2900, 3800, 4100</series>
</chart>
```

4200, 5320, 6010, 7340, 6900, 8200

2000, 2600, 3100, 2900, 3800, 4100

`smooth` on the chart curves every line; `area` on a series fills under that one only. A gap in the numbers is written
`-`: `5, 8, -, 9`.

## 3. Scatter

A scatter plot has no categories: each point is `[x, y]`, and both axes are numbers.

```coqui
<chart type="scatter" title="Longer notes link more" x-label="words" y-label="links">
<series name="Notes" data="[[120, 1], [340, 4], [560, 5], [800, 9], [260, 2], [1100, 11], [450, 6], [690, 7], [930, 8], [180, 3]]"/>
<option>{"xAxis": {"min": 100}, "tooltip": {"formatter": "{c}"}}</option>
</chart>
```

{"xAxis": {"min": 100}, "tooltip": {"formatter": "{c}"}}

The `<option>` here is ECharts' own: it starts the words axis at 100 rather than 0, and has the tooltip show a point as
`[x, y]`. *Going further* says more.

## 4. Radar

Each `<axis>` is a spoke, with the most it can be. Each series gives one number per spoke, in the same order.

```coqui
<chart type="radar" title="Two notebooks" area>
<axis name="Notes" max="100"/>
<axis name="Links" max="100"/>
<axis name="Tags" max="100"/>
<axis name="Tasks done" max="100"/>
<axis name="Words" max="100"/>
<series name="Work">80, 50, 70, 30, 90</series>
<series name="Home">40, 90, 50, 80, 30</series>
</chart>
```

80, 50, 70, 30, 90

40, 90, 50, 80, 30

Leave out `max` and every spoke goes a little past the largest number.

## 5. Pie and donut

A pie is made of slices, each a name and a value; Coqui works out the shares.

```coqui
<chart type="donut" title="Where the notes are">
<slice name="Journal" value="148"/>
<slice name="Projects" value="62"/>
<slice name="Reading" value="41"/>
<slice name="Recipes" value="17"/>
</chart>
```

`type="pie"` draws it whole. A slice takes a `color` of its own: `<slice name="Journal" value="148" color="#b02f2b"/>`.

## 6. Heatmap

A heatmap is a grid: `x` names its columns, `y` its rows, and each point is `[column, row, value]`, counted from 0.

```coqui
<chart type="heatmap" title="When I write" x="Mon,Tue,Wed,Thu,Fri,Sat,Sun" y="Morning,Afternoon,Evening" height="260">
<series name="Notes" data="[[0,0,3],[1,0,5],[2,0,2],[3,0,6],[4,0,4],[5,0,1],[6,0,0],[0,1,1],[1,1,2],[2,1,4],[3,1,1],[4,1,3],[5,1,5],[6,1,2],[0,2,6],[1,2,4],[2,2,7],[3,2,5],[4,2,2],[5,2,3],[6,2,8]]"/>
</chart>
```

The bar under it is the scale of colours; drag its ends to show only some of the values.

## 7. Gauge

One number on a dial, from 0 to 100 unless an `<option>` says otherwise.

```coqui
<chart type="gauge" title="Reading goal" height="280">
<slice name="% read" value="72"/>
</chart>
```

## 8. Sankey

A flow: each `<node>` is a place, and each `<edge>` carries an amount from one to another. The width of a band is its
amount.

```coqui
<chart type="sankey" title="Where the week went">
<node name="Week"/>
<node name="Writing"/>
<node name="Reading"/>
<node name="Journal"/>
<node name="Projects"/>
<node name="Books"/>
<node name="Papers"/>
<edge source="Week" target="Writing" value="12"/>
<edge source="Week" target="Reading" value="8"/>
<edge source="Writing" target="Journal" value="5"/>
<edge source="Writing" target="Projects" value="7"/>
<edge source="Reading" target="Books" value="6"/>
<edge source="Reading" target="Papers" value="2"/>
</chart>
```

`type="graph"` takes the same nodes and edges and draws them as a web that settles into place.

## The same, in Scheme

A chart can also be made by a script, which is how one shows numbers that come from the vault. `(chart ...)` takes the
kind first, the attributes as keywords, and `(series ...)`, `(axis ...)` and `(slice ...)` for the data. This draws the
bar chart above:

```scheme
@(chart :bar
        :title "Notes written"
        :x '("Mon" "Tue" "Wed" "Thu" "Fri" "Sat" "Sun")
        :y-label "notes"
        (series "This week" '(5 8 3 9 6 2 1))
        (series "Last week" '(4 6 6 7 5 3 0)))
```

And `:data` takes names and values as a list, so a count of the vault is a chart in a line or two:

```scheme
@(chart :donut
        :title "Notes by tag"
        :data (map (lambda (tag) (list tag (length (note-query :tag tag))))
                   '("journal" "project" "reading")))
```

See [How to use scripts](How%20to%20use%20scripts.md) for `@(...)` and the rest of what a script can do.

## Going further

Coqui's tags cover the common charts. Everything else ECharts can draw is set with an `<option>`, whose body is an
ECharts option object as JSON, as the scatter plot above has. It is laid over what Coqui made, key by key: an object in
it changes only the keys it names (`{"yAxis": {"min": 0}}` keeps the rest of the axis), and a list in it takes the place
of Coqui's whole (so an `<option>` with `"series"` must give every series, data and all). In Scheme it is
`:option` with the same JSON as a string.

What to write in it is in ECharts' own documentation:

- the [option reference](https://echarts.apache.org/en/option.html), every key, by where it goes (`title`, `xAxis`, `series-bar`, `visualMap`, …);
- the [examples](https://echarts.apache.org/examples/en/index.html), each with its option beside it to copy from;
- the [handbook](https://echarts.apache.org/handbook/en/get-started/), for how the parts fit together.

An option from an example is written for its own data: keep its styling and layout, and leave its data out, so the
chart keeps drawing the note's numbers. Some kinds need more than the tags give, such as a treemap or sunburst whose
slices hold slices: give their `series` whole in an `<option>`. A chart that cannot be drawn says why in its place.
