const scenarios = [
  {"wait": true, "answer":"先选一个方向，再填写起点。\n\n{{radio:next:example:看例子}} {{radio:next:proof:做推导}}\n\n从第 {{text:step}} 步开始。\n\n{{checkbox:detail:展开中间步骤}}"},
  {"wait": true, "answer":"这一步还有什么疑问？\n\n{{textarea:question}}"},
  {"wait": false, "answer":"请把结果填在表内，随下一条消息提交。\n\n| 步骤 | 结果 |\n| --- | --- |\n| 代入 | {{text:result}} |\n| 复核 | {{checkbox:checked:已复核}} |"},
  {"wait": false, "answer":"已收到练习答案。"}
];
scenarios.decision = {
    question:'下面先讨论哪一部分？',
    options:[
        {label:'看例子',description:'先用具体数值演示，再归纳规律。'},
        {label:'做推导',description:'从条件出发，逐步推导通式。'}
    ]
};
if (typeof module !== "undefined") module.exports = scenarios;
