; Strop additions, after the upstream highlights.
(function_declaration
  name: [(identifier) @function.definition
         (dot_index_expression field: (identifier) @function.definition)
         (method_index_expression method: (identifier) @function.definition)])
(assignment_statement
  (variable_list . name: (identifier) @function.definition)
  (expression_list . value: (function_definition)))
(field name: (identifier) @function.definition value: (function_definition))
